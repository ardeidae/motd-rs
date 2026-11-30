//! Compact text layout: header lines, alert line, then the column grid.
//!
//! Every line is built as [`Line`]: pieces of text whose width in cells is
//! known before any colour escape is added. Alignment, padding and cutting
//! therefore never have to measure escapes, and no line is ever wider than
//! the requested width.

use crate::config::{Column, HeaderItem};
use crate::model::{
    Report, Section, SectionId, Status, Value, load_items, memory_items, users_items,
};

use super::{
    BAR_WIDTH, Glyphs, Icon, OutputCharset, Palette, UNKNOWN, bar, format_percent, format_size,
    format_uptime, sanitize, truncate_middle,
};

/// Columns of the grid at their narrowest, as in the default 100-column look.
const COLUMN_WIDTH: usize = 32;
/// Spaces between two grid columns.
const GAP: usize = 2;
/// Spaces between two parts of a header line.
const HEADER_SEP: usize = 2;
/// Spaces between two alerts: wider than inside an alert, so they stand apart.
const ALERT_SEP: usize = 3;
/// A label gets at least this many cells before the bar is given up for it.
const MIN_LABEL: usize = 6;
/// Width of `100%`.
const PERCENT_WIDTH: usize = 4;
/// Width of a [`format_size`] value.
const SIZE_WIDTH: usize = 4;
/// Width of `used/total`.
const RATIO_WIDTH: usize = 2 * SIZE_WIDTH + 1;
/// Marks a line cut at its end (7-bit, like the middle cut of labels).
const CUT: &str = "~";
/// Shown with the alert marker when the config file was rejected.
const CONFIG_ALERT: &str = "config error (motd-rs --check-config)";

/// What the text layout needs to know, resolved once by the caller.
#[derive(Debug, Clone, Copy)]
pub struct TextOptions<'a> {
    /// Maximum line width, in cells.
    pub width: usize,
    /// Rows per grid column before `+N more` (at least 1).
    pub max_rows: usize,
    /// Header parts, in order.
    pub header: &'a [HeaderItem],
    /// Grid columns, in order.
    pub columns: &'a [Column],
    /// Icon set.
    pub glyphs: Glyphs,
    /// Colours, or none.
    pub palette: Palette,
    /// Output charset for system strings.
    pub charset: OutputCharset,
}

/// The whole report as text, one `\n` after each line.
#[must_use]
pub fn render(report: &Report, options: &TextOptions<'_>) -> String {
    let mut out = String::new();
    for line in header_lines(report, options)
        .into_iter()
        .chain(grid_lines(report, options))
    {
        out.push_str(&line.render(options.palette));
        out.push('\n');
    }
    out
}

/// How a piece of text is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    /// Default colour.
    Plain,
    /// The colour of a status.
    Status(Status),
    /// Already painted (escapes inside): this many cells wide.
    Raw(usize),
}

/// A run of text with one style.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Span {
    text: String,
    style: Style,
    /// Never cut in two: an icon slot (the glyph must keep its space) or
    /// painted text.
    atomic: bool,
}

impl Span {
    fn width(&self) -> usize {
        match self.style {
            Style::Raw(width) => width,
            _ => self.text.chars().count(),
        }
    }
}

/// One output line, before painting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Line {
    spans: Vec<Span>,
}

impl Line {
    fn new() -> Self {
        Self::default()
    }

    fn width(&self) -> usize {
        self.spans.iter().map(Span::width).sum()
    }

    fn push(&mut self, text: impl Into<String>, style: Style) -> &mut Self {
        let text = text.into();
        if !text.is_empty() {
            self.spans.push(Span {
                text,
                style,
                atomic: matches!(style, Style::Raw(_)),
            });
        }
        self
    }

    fn plain(&mut self, text: impl Into<String>) -> &mut Self {
        self.push(text, Style::Plain)
    }

    fn status(&mut self, status: Status, text: impl Into<String>) -> &mut Self {
        self.push(text, Style::Status(status))
    }

    /// `?`, in the colour of unknown values.
    fn unknown(&mut self) -> &mut Self {
        self.status(Status::Unknown, UNKNOWN)
    }

    /// The icon slot of `icon`: a word, a glyph or nothing, always with its
    /// trailing space and never cut.
    fn icon(&mut self, glyphs: Glyphs, icon: Icon, style: Style) -> &mut Self {
        let text = glyphs.prefix(icon);
        if !text.is_empty() {
            self.spans.push(Span {
                text: text.to_owned(),
                style,
                atomic: true,
            });
        }
        self
    }

    fn spaces(&mut self, count: usize) -> &mut Self {
        self.plain(" ".repeat(count))
    }

    fn append(&mut self, other: Self) -> &mut Self {
        self.spans.extend(other.spans);
        self
    }

    /// Spaces up to `width` cells (nothing when already as wide).
    fn pad_to(&mut self, width: usize) -> &mut Self {
        let missing = width.saturating_sub(self.width());
        self.spaces(missing)
    }

    /// Cuts the end so the line is at most `width` cells, marking the cut
    /// with `~`. An atomic span that does not fit whole is dropped.
    fn fit(&mut self, width: usize) {
        if self.width() <= width {
            return;
        }
        let room = width.saturating_sub(CUT.len());
        let mut used = 0;
        let mut kept = Vec::new();
        for span in self.spans.drain(..) {
            let span_width = span.width();
            if used + span_width <= room {
                used += span_width;
                kept.push(span);
                continue;
            }
            let take = room - used;
            if !span.atomic && take > 0 {
                kept.push(Span {
                    text: span.text.chars().take(take).collect(),
                    ..span
                });
            }
            break;
        }
        self.spans = kept;
        if width >= CUT.len() {
            self.plain(CUT);
        }
    }

    fn render(&self, palette: Palette) -> String {
        let mut out = String::new();
        for span in &self.spans {
            match span.style {
                Style::Plain | Style::Raw(_) => out.push_str(&span.text),
                Style::Status(status) => out.push_str(&palette.status(status, &span.text)),
            }
        }
        out
    }
}

/// Places `parts` on lines of at most `width` cells, `sep` spaces apart. A
/// part is never split: it starts a new line when it does not fit, and is
/// cut only when it is wider than a whole line.
fn flow(parts: Vec<Line>, sep: usize, width: usize) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for mut part in parts {
        match lines.last_mut() {
            Some(line) if line.width() + sep + part.width() <= width => {
                line.spaces(sep).append(part);
            }
            _ => {
                part.fit(width);
                lines.push(part);
            }
        }
    }
    lines
}

// Header

/// The header lines, in the configured order. The host and the alerts take
/// lines of their own; the other parts in between share flowing lines.
fn header_lines(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut parts = Vec::new();
    for item in options.header {
        match item {
            HeaderItem::Host => {
                lines.extend(flow(std::mem::take(&mut parts), HEADER_SEP, options.width));
                lines.extend(host_lines(report, options));
            }
            HeaderItem::Alerts => {
                lines.extend(flow(std::mem::take(&mut parts), HEADER_SEP, options.width));
                lines.extend(flow(alerts(report, options), ALERT_SEP, options.width));
            }
            HeaderItem::Net => parts.extend(net_part(report, options)),
            HeaderItem::Users => parts.extend(users_part(report, options)),
            HeaderItem::Load => parts.extend(load_parts(report, options)),
            // No collector yet: nothing to show, like a machine without the
            // sensor.
            HeaderItem::Temp | HeaderItem::Pressure => {}
        }
    }
    lines.extend(flow(parts, HEADER_SEP, options.width));
    lines
}

/// `hostname  OS  kernel arch  up 19d 0h06m`, then the local time at the
/// right edge. Missing parts are skipped, except the hostname, shown as `?`.
fn host_lines(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let host = &report.host;
    let text = |s: &str| sanitize(s, options.charset);
    let mut first = Line::new();
    match &host.hostname {
        Some(name) => first.plain(text(name)),
        None => first.unknown(),
    };
    let mut parts = vec![first];
    if let Some(os) = &host.os {
        parts.push(line_of(text(os)));
    }
    let kernel_arch: Vec<String> = [&host.kernel, &host.arch]
        .into_iter()
        .flatten()
        .map(|s| text(s))
        .collect();
    if !kernel_arch.is_empty() {
        parts.push(line_of(kernel_arch.join(" ")));
    }
    if let Some(secs) = host.uptime_secs {
        parts.push(line_of(format!("up {}", format_uptime(secs))));
    }
    let mut lines = flow(parts, HEADER_SEP, options.width);
    if let Some(time) = &host.local_time {
        // The time zone name comes from the system's tz database.
        let mut time = line_of(text(time));
        time.fit(options.width);
        let right = options.width - time.width();
        match lines.last_mut() {
            Some(line) if line.width() + HEADER_SEP <= right => {
                line.pad_to(right).append(time);
            }
            _ => {
                let mut line = Line::new();
                line.pad_to(right).append(time);
                lines.push(line);
            }
        }
    }
    lines
}

fn line_of(text: String) -> Line {
    let mut line = Line::new();
    line.plain(text);
    line
}

/// `net eth0 192.0.2.4 2001:db8::4`: the default-route interface, then its
/// IPv4 and IPv6 addresses. The interface is repeated only when IPv6 leaves
/// through another one (`net eth0 192.0.2.4  wg0 2001:db8::4`). None without
/// a network section or without any default route.
fn net_part(report: &Report, options: &TextOptions<'_>) -> Option<Line> {
    let section = report.section(SectionId::Network)?;
    let mut line = Line::new();
    line.icon(options.glyphs, Icon::Net, Style::Plain);
    if section.error.is_some() {
        line.unknown();
        return Some(line);
    }
    let mut previous: Option<&str> = None;
    for (index, item) in section.items.iter().enumerate() {
        let Value::Address { interface, addr } = &item.value else {
            if index > 0 {
                line.spaces(HEADER_SEP);
            }
            line.plain(format!("{} ", item.label)).unknown();
            previous = None;
            continue;
        };
        if previous == Some(interface.as_str()) {
            line.plain(" ");
        } else {
            if index > 0 {
                line.spaces(HEADER_SEP);
            }
            line.plain(format!("{} ", sanitize(interface, options.charset)));
        }
        match addr {
            Some(addr) => line.plain(addr.to_string()),
            None => line.unknown(),
        };
        previous = Some(interface);
    }
    (!section.items.is_empty()).then_some(line)
}

/// `users 1 (2 sessions)`: distinct people, then their sessions when there
/// are more sessions than people. None without a users section or when the
/// system keeps no session records.
fn users_part(report: &Report, options: &TextOptions<'_>) -> Option<Line> {
    let section = report.section(SectionId::Users)?;
    let mut line = Line::new();
    line.icon(options.glyphs, Icon::Users, Style::Plain);
    if section.error.is_some() {
        line.unknown();
        return Some(line);
    }
    let count = |label: &str| {
        section.items.iter().find_map(|i| match i.value {
            Value::Count(n) if i.label == label => Some(n),
            _ => None,
        })
    };
    let users = count(users_items::USERS)?;
    match count(users_items::SESSIONS) {
        Some(sessions) if sessions > users => line.plain(format!("{users} ({sessions} sessions)")),
        _ => line.plain(users.to_string()),
    };
    Some(line)
}

/// `procs 98` and `load 1.56 2.67 3.05 /4`, the averages in the colour of
/// the load status. Nothing without a load section.
fn load_parts(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let Some(section) = report.section(SectionId::Load) else {
        return Vec::new();
    };
    let mut load = Line::new();
    load.icon(options.glyphs, Icon::Load, Style::Plain);
    if section.error.is_some() {
        load.unknown();
        return vec![load];
    }
    let item = |label: &str| section.items.iter().find(|i| i.label == label);
    let mut procs = Line::new();
    procs.icon(options.glyphs, Icon::Procs, Style::Plain);
    match item(load_items::PROCS).map(|i| &i.value) {
        Some(Value::Count(n)) => procs.plain(n.to_string()),
        _ => procs.unknown(),
    };
    match item(load_items::LOAD) {
        Some(found) => match &found.value {
            Value::Load { hundredths, cpus } => {
                let averages: Vec<String> = hundredths
                    .iter()
                    .map(|h| format!("{}.{:02}", h / 100, h % 100))
                    .collect();
                load.status(found.status, averages.join(" ")).plain(" /");
                if *cpus == 0 {
                    load.unknown();
                } else {
                    load.plain(cpus.to_string());
                }
            }
            _ => {
                load.unknown();
            }
        },
        None => {
            load.unknown();
        }
    }
    vec![procs, load]
}

/// One part per critical row of the grid sections (`!! /home 91%`,
/// `!! nginx failed`), after the config error when there is one. They are
/// repeated here so a problem is seen even when its column is cut or hidden.
/// Inodes have no grid row (they would double the disk rows for a number
/// that is nearly always low), so this line is the only place a critical
/// one shows: `!! /var inodes 95%`.
fn alerts(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let mut parts = Vec::new();
    if report.meta.config_error.is_some() {
        let mut line = Line::new();
        line.icon(options.glyphs, Icon::Alert, Style::Status(Status::Warn))
            .plain(CONFIG_ALERT);
        parts.push(line);
    }
    let grid = [
        SectionId::Disks,
        SectionId::Memory,
        SectionId::Services,
        SectionId::Ports,
    ];
    for section in grid.iter().filter_map(|id| report.section(*id)) {
        for item in section.items.iter().filter(|i| i.status == Status::Crit) {
            let (what, value) = match &item.value {
                Value::Usage { used, total } => ("", format_percent(*used, *total)),
                Value::Inodes { used, total } => ("inodes ", format_percent(*used, *total)),
                Value::State(state) => ("", state.as_str().to_owned()),
                _ => continue,
            };
            let mut line = Line::new();
            line.icon(options.glyphs, Icon::Alert, Style::Status(item.status))
                .plain(format!("{} {what}", sanitize(&item.label, options.charset)))
                .status(item.status, value);
            parts.push(line);
        }
    }
    parts
}

// Grid

/// The value part of a grid row.
#[derive(Debug, Clone)]
enum Cells {
    /// Bar, percentage, then the total (disks) or `used/total` (memory).
    Usage { used: u64, total: u64, ratio: bool },
    /// One word: a state, `none`, `?`.
    Word(String, Style),
}

/// One row of a grid column, before the column width is known.
#[derive(Debug, Clone)]
enum Row {
    /// A label, then its value.
    Pair {
        label: String,
        cells: Cells,
        status: Status,
    },
    /// A whole line of its own (`cache 1.1G  buffers 28M`, a failed section).
    Free(Line, Status),
}

impl Row {
    const fn status(&self) -> Status {
        match self {
            Self::Pair { status, .. } | Self::Free(_, status) => *status,
        }
    }
}

/// A grid column with its rows.
#[derive(Debug, Clone)]
struct Block {
    icon: Icon,
    title: &'static str,
    status: Status,
    rows: Vec<Row>,
    /// States line up on their right edge. Usage values have a fixed
    /// layout, and `?` or `none` sit where the bar starts.
    align_right: bool,
}

/// The grid: each configured column with something to show, laid out in 3,
/// 2 or 1 columns depending on the width. With fewer columns than blocks,
/// block `i` goes under block `i - n` (SERVICES under DISKS in 2 columns).
fn grid_lines(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let blocks: Vec<Block> = options
        .columns
        .iter()
        .filter_map(|column| block(report, *column, options.charset))
        .collect();
    if blocks.is_empty() {
        return Vec::new();
    }
    let fits = if options.width >= 3 * COLUMN_WIDTH + 2 * GAP {
        3
    } else if options.width >= 2 * COLUMN_WIDTH + GAP {
        2
    } else {
        1
    };
    let count = fits.min(blocks.len());
    let mut columns: Vec<Vec<&Block>> = vec![Vec::new(); count];
    for (index, block) in blocks.iter().enumerate() {
        if let Some(column) = columns.get_mut(index % count) {
            column.push(block);
        }
    }
    let natural: Vec<usize> = columns
        .iter()
        .map(|c| {
            c.iter()
                .map(|b| natural_width(b, options))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let widths = share_width(&natural, options.width.saturating_sub(GAP * (count - 1)));
    let mut starts = Vec::with_capacity(count);
    let mut start = 0;
    for width in &widths {
        starts.push(start);
        start += width + GAP;
    }
    let columns: Vec<Vec<Line>> = columns
        .iter()
        .zip(&widths)
        .map(|(blocks, width)| {
            blocks
                .iter()
                .flat_map(|block| block_lines(block, *width, options))
                .collect()
        })
        .collect();
    let height = columns.iter().map(Vec::len).max().unwrap_or(0);
    let mut lines = Vec::with_capacity(height);
    for row in 0..height {
        let cells: Vec<Option<&Line>> = columns.iter().map(|c| c.get(row)).collect();
        // Padding only up to the last column with something on this row: no
        // trailing spaces.
        let last = cells.iter().rposition(Option::is_some).unwrap_or(0);
        let mut line = Line::new();
        for (cell, start) in cells.into_iter().zip(&starts).take(last + 1) {
            line.pad_to(*start);
            if let Some(cell) = cell {
                line.append(cell.clone());
            }
        }
        lines.push(line);
    }
    lines
}

/// Splits `room` cells between columns that would like `natural` cells
/// each: a column gets what it needs when that is within an even share, and
/// what it leaves goes to the wider ones. So the columns stay as compact as
/// their content, and only the widest are squeezed (their labels cut).
fn share_width(natural: &[usize], room: usize) -> Vec<usize> {
    let mut widths = vec![0; natural.len()];
    let mut left: Vec<usize> = (0..natural.len()).collect();
    let mut room = room;
    while !left.is_empty() {
        let share = room / left.len();
        let (fit, wide): (Vec<usize>, Vec<usize>) = left
            .iter()
            .partition(|&&i| natural.get(i).is_some_and(|&n| n <= share));
        if fit.is_empty() {
            for i in wide {
                if let Some(width) = widths.get_mut(i) {
                    *width = share;
                }
            }
            break;
        }
        for i in fit {
            if let (Some(width), Some(&need)) = (widths.get_mut(i), natural.get(i)) {
                *width = need;
                room -= need;
            }
        }
        left = wide;
    }
    widths
}

impl Block {
    /// The rows replaced by `+N more` when there are more than `max_rows`:
    /// the summary takes the place of the last row.
    fn hidden(&self, max_rows: usize) -> Option<&[Row]> {
        if self.rows.len() > max_rows {
            self.rows.get(max_rows.saturating_sub(1)..)
        } else {
            None
        }
    }

    /// The label and value of each row that has them.
    fn pairs(&self) -> impl Iterator<Item = (&String, &Cells)> {
        self.rows.iter().filter_map(|row| match row {
            Row::Pair { label, cells, .. } => Some((label, cells)),
            Row::Free(..) => None,
        })
    }
}

/// The block of a configured column, or None when it has nothing to show
/// (section not collected, nothing watched).
fn block(report: &Report, column: Column, charset: OutputCharset) -> Option<Block> {
    let shown = |id| {
        report
            .section(id)
            .filter(|s| s.error.is_some() || !s.items.is_empty())
    };
    match column {
        Column::Disks => {
            let section = shown(SectionId::Disks)?;
            Some(Block {
                icon: Icon::Disks,
                title: "DISKS",
                status: section.status,
                rows: usage_rows(section, false, charset),
                align_right: false,
            })
        }
        Column::Memory => {
            let section = shown(SectionId::Memory)?;
            Some(Block {
                icon: Icon::Memory,
                title: "MEMORY",
                status: section.status,
                rows: memory_rows(section),
                align_right: false,
            })
        }
        Column::Services => {
            let services = shown(SectionId::Services);
            let ports = shown(SectionId::Ports);
            let (icon, title) = if services.is_some() {
                (Icon::Services, "SERVICES")
            } else {
                (Icon::Ports, "PORTS")
            };
            let sections: Vec<&Section> = [services, ports].into_iter().flatten().collect();
            if sections.is_empty() {
                return None;
            }
            Some(Block {
                icon,
                title,
                status: Status::worst(sections.iter().map(|s| s.status)),
                rows: sections
                    .iter()
                    .flat_map(|s| state_rows(s, charset))
                    .collect(),
                align_right: true,
            })
        }
    }
}

/// `? timeout`: the single row of a section that failed.
fn failed_row(section: &Section) -> Option<Row> {
    let reason = section.error?;
    let mut line = Line::new();
    line.unknown().plain(format!(" {reason}"));
    Some(Row::Free(line, Status::Unknown))
}

fn usage_rows(section: &Section, ratio: bool, charset: OutputCharset) -> Vec<Row> {
    if let Some(row) = failed_row(section) {
        return vec![row];
    }
    section
        .items
        .iter()
        .filter(|item| !matches!(item.value, Value::Inodes { .. }))
        .map(|item| Row::Pair {
            label: sanitize(&item.label, charset),
            cells: match item.value {
                Value::Usage { used, total } => Cells::Usage { used, total, ratio },
                _ => Cells::Word(UNKNOWN.to_owned(), Style::Status(Status::Unknown)),
            },
            status: item.status,
        })
        .collect()
}

/// `ram` and `swap` as usage rows (`swap none` without swap), then the
/// informational amounts together on one line.
fn memory_rows(section: &Section) -> Vec<Row> {
    if let Some(row) = failed_row(section) {
        return vec![row];
    }
    let mut rows = Vec::new();
    let mut extra = Line::new();
    for item in &section.items {
        match &item.value {
            Value::Usage { total: 0, .. } if item.label == memory_items::SWAP => {
                rows.push(Row::Pair {
                    label: item.label.clone(),
                    cells: Cells::Word("none".to_owned(), Style::Plain),
                    status: item.status,
                });
            }
            Value::Usage { used, total } => rows.push(Row::Pair {
                label: item.label.clone(),
                cells: Cells::Usage {
                    used: *used,
                    total: *total,
                    ratio: true,
                },
                status: item.status,
            }),
            Value::Bytes(bytes) => {
                if extra.width() > 0 {
                    extra.spaces(HEADER_SEP);
                }
                extra.plain(format!("{} {}", item.label, format_size(*bytes)));
            }
            Value::Missing
                if item.label == memory_items::RAM || item.label == memory_items::SWAP =>
            {
                rows.push(Row::Pair {
                    label: item.label.clone(),
                    cells: Cells::Word(UNKNOWN.to_owned(), Style::Status(Status::Unknown)),
                    status: item.status,
                });
            }
            // Cache and buffers are informational: skipped when unreadable.
            _ => {}
        }
    }
    if extra.width() > 0 {
        rows.push(Row::Free(extra, Status::Ok));
    }
    rows
}

/// One row per watched service or port: its label and its state word.
fn state_rows(section: &Section, charset: OutputCharset) -> Vec<Row> {
    if let Some(row) = failed_row(section) {
        return vec![row];
    }
    section
        .items
        .iter()
        .map(|item| {
            let cells = match item.value {
                Value::State(state) => {
                    Cells::Word(state.as_str().to_owned(), Style::Status(item.status))
                }
                _ => Cells::Word(UNKNOWN.to_owned(), Style::Status(Status::Unknown)),
            };
            Row::Pair {
                label: sanitize(&item.label, charset),
                cells,
                status: item.status,
            }
        })
        .collect()
}

/// Width of a usage value: `[bar] 67%  38G` or `[bar] 31% 1.2G/3.8G`.
const fn usage_width(ratio: bool, with_bar: bool) -> usize {
    let bar = if with_bar { BAR_WIDTH + 3 } else { 0 };
    bar + PERCENT_WIDTH + 1 + if ratio { RATIO_WIDTH } else { SIZE_WIDTH }
}

/// Where the parts of a block's rows go, for one column width.
struct Layout {
    /// Whether usage rows show their bar.
    with_bar: bool,
    /// Cells for the labels (cut in the middle when longer).
    label_width: usize,
    /// Cells for the widest value.
    value_width: usize,
    /// Whether values line up on their right edge.
    align_right: bool,
}

impl Layout {
    fn new(block: &Block, width: usize) -> Self {
        let label_need = block
            .pairs()
            .map(|(l, _)| l.chars().count())
            .max()
            .unwrap_or(0);
        let value_width = |with_bar| {
            block
                .pairs()
                .map(|(_, cells)| match cells {
                    Cells::Usage { ratio, .. } => usage_width(*ratio, with_bar),
                    Cells::Word(word, _) => word.chars().count(),
                })
                .max()
                .unwrap_or(0)
        };
        // The bar is the first thing given up on a narrow screen: the number
        // carries the same information.
        let room = |with_bar| width.saturating_sub(value_width(with_bar) + 1);
        let with_bar = room(true) >= label_need.min(MIN_LABEL);
        Self {
            with_bar,
            label_width: label_need.min(room(with_bar)),
            value_width: value_width(with_bar),
            align_right: block.align_right,
        }
    }
}

/// The width `block` takes when nothing has to be cut.
fn natural_width(block: &Block, options: &TextOptions<'_>) -> usize {
    let layout = Layout::new(block, usize::MAX);
    let pairs = if block.pairs().next().is_some() {
        layout.label_width + 1 + layout.value_width
    } else {
        0
    };
    let free = block
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Free(line, _) => Some(line.width()),
            Row::Pair { .. } => None,
        })
        .max()
        .unwrap_or(0);
    let title = options.glyphs.prefix(block.icon).chars().count() + block.title.len();
    let more = block
        .hidden(options.max_rows)
        .map_or(0, |hidden| more_text(hidden.len()).len());
    pairs.max(free).max(title).max(more)
}

/// The title line and the rows of `block`, each at most `width` cells.
/// Past `max_rows` rows, the last shown row is `+N more`, in the colour of
/// the worst hidden row.
fn block_lines(block: &Block, width: usize, options: &TextOptions<'_>) -> Vec<Line> {
    let mut title = Line::new();
    title
        .icon(options.glyphs, block.icon, Style::Status(block.status))
        .status(block.status, block.title);
    title.fit(width);

    let layout = Layout::new(block, width);
    let hidden = block.hidden(options.max_rows);
    let shown = block.rows.len() - hidden.map_or(0, <[Row]>::len);
    let mut lines = vec![title];
    for row in block.rows.iter().take(shown) {
        let mut line = match row {
            Row::Free(line, _) => line.clone(),
            Row::Pair {
                label,
                cells,
                status,
            } => {
                let mut line = Line::new();
                line.plain(truncate_middle(label, layout.label_width))
                    .pad_to(layout.label_width)
                    .plain(" ");
                match cells {
                    Cells::Usage { used, total, ratio } => {
                        usage_cells(
                            &mut line,
                            *used,
                            *total,
                            *ratio,
                            *status,
                            layout.with_bar,
                            options,
                        );
                    }
                    Cells::Word(word, style) => {
                        if layout.align_right {
                            line.spaces(layout.value_width.saturating_sub(word.chars().count()));
                        }
                        line.push(word.clone(), *style);
                    }
                }
                line
            }
        };
        line.fit(width);
        lines.push(line);
    }
    if let Some(hidden) = hidden {
        let worst = Status::worst(hidden.iter().map(Row::status));
        let text = more_text(hidden.len());
        let mut line = Line::new();
        if worst == Status::Ok {
            line.plain(text);
        } else {
            line.status(worst, text);
        }
        line.fit(width);
        lines.push(line);
    }
    lines
}

fn more_text(hidden: usize) -> String {
    format!("+{hidden} more")
}

/// `[######----]  67%  38G` (disks) or `[###-------]  31% 1.2G/3.8G`
/// (memory: `ratio`).
fn usage_cells(
    line: &mut Line,
    used: u64,
    total: u64,
    ratio: bool,
    status: Status,
    with_bar: bool,
    options: &TextOptions<'_>,
) {
    if with_bar {
        line.push(
            bar(used, total, status, options.palette),
            Style::Raw(BAR_WIDTH + 2),
        )
        .plain(" ");
    }
    let percent = format_percent(used, total);
    line.spaces(PERCENT_WIDTH.saturating_sub(percent.len()))
        .status(status, percent)
        .plain(" ");
    let size = if ratio {
        format!("{}/{}", format_size(used), format_size(total))
    } else {
        format_size(total)
    };
    let size_width = if ratio { RATIO_WIDTH } else { SIZE_WIDTH };
    line.spaces(size_width.saturating_sub(size.len()))
        .plain(size);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Display, Icons, Thresholds};
    use crate::model::{Host, Item, Meta, ServiceState};

    const GIB: u64 = 1 << 30;

    fn usage(used: u64, total: u64) -> Value {
        Value::Usage { used, total }
    }

    fn state(state: ServiceState) -> Value {
        Value::State(state)
    }

    /// The machine of the default look: a full `/home`, a stopped `httpd`,
    /// a closed port.
    fn report() -> Report {
        let mut sections = vec![
            Section::new(
                SectionId::Load,
                vec![
                    Item::new(
                        load_items::LOAD,
                        Value::Load {
                            hundredths: [12, 8, 5],
                            cpus: 4,
                        },
                    ),
                    Item::new(load_items::PROCS, Value::Count(131)),
                ],
            ),
            Section::new(
                SectionId::Memory,
                vec![
                    Item::new(memory_items::RAM, usage(1_288_490_189, 4_080_218_931)),
                    Item::new(memory_items::SWAP, usage(1 << 20, 100 << 20)),
                    Item::new(memory_items::CACHE, Value::Bytes(1_181_116_006)),
                    Item::new(memory_items::BUFFERS, Value::Bytes(28 << 20)),
                ],
            ),
            Section::new(
                SectionId::Disks,
                vec![
                    Item::new("/", usage(38 * GIB * 67 / 100, 38 * GIB)),
                    Item::new("/home", usage(4 * GIB * 91 / 100, 4 * GIB)),
                    Item::new("/boot/efi", usage((222 << 20) * 13 / 100, 222 << 20)),
                ],
            ),
            Section::new(
                SectionId::Network,
                vec![
                    Item::new(
                        "ipv4",
                        Value::Address {
                            interface: "eth0".into(),
                            addr: "192.0.2.4".parse().ok(),
                        },
                    ),
                    Item::new(
                        "ipv6",
                        Value::Address {
                            interface: "eth0".into(),
                            addr: "2001:db8::4".parse().ok(),
                        },
                    ),
                ],
            ),
            Section::new(
                SectionId::Users,
                vec![
                    Item::new(users_items::USERS, Value::Count(1)),
                    Item::new(users_items::SESSIONS, Value::Count(2)),
                    Item::new(users_items::REMOTE, Value::Count(1)),
                ],
            ),
            Section::new(
                SectionId::Ports,
                vec![
                    Item::new("22/tcp", state(ServiceState::Listening)),
                    Item::new("80/tcp", state(ServiceState::Closed)),
                ],
            ),
            Section::new(
                SectionId::Services,
                vec![
                    Item::new("sshd", state(ServiceState::Running)),
                    Item::new("httpd", state(ServiceState::Inactive)),
                ],
            ),
        ];
        crate::eval::evaluate(&mut sections, &Thresholds::default());
        Report {
            generated_at: 0,
            host: Host {
                hostname: Some("raspberrypi".into()),
                os: Some("Debian GNU/Linux 13 (trixie)".into()),
                kernel: Some("6.12.20-v8".into()),
                arch: Some("aarch64".into()),
                uptime_secs: Some(19 * 86_400 + 26 * 60),
                local_time: Some("Tue 24 Nov 10:26 CET".into()),
            },
            sections,
            meta: Meta::default(),
        }
    }

    fn text(report: &Report, width: usize, icons: Icons, colour: bool) -> String {
        let display = Display::default();
        let charset = OutputCharset::Utf8;
        render(
            report,
            &TextOptions {
                width,
                max_rows: usize::from(display.max_rows),
                header: &display.header,
                columns: &display.columns,
                glyphs: Glyphs::new(icons, charset),
                palette: Palette::new(colour),
                charset,
            },
        )
    }

    fn plain(report: &Report, width: usize) -> String {
        text(report, width, Icons::Ascii, false)
    }

    fn section_mut(report: &mut Report, id: SectionId) -> &mut Section {
        report.sections.iter_mut().find(|s| s.id == id).unwrap()
    }

    /// Removes the colour escapes (`ESC [ … m`).
    fn strip(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(|&c| c == 'm');
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn default_look_at_100_columns() {
        assert_eq!(
            plain(&report(), 100),
            "\
raspberrypi  Debian GNU/Linux 13 (trixie)  6.12.20-v8 aarch64  up 19d 0h26m     Tue 24 Nov 10:26 CET
net eth0 192.0.2.4 2001:db8::4  users 1 (2 sessions)  procs 131  load 0.12 0.08 0.05 /4
!! /home 91%   !! httpd inactive   !! 80/tcp closed
DISKS                             MEMORY                            SERVICES
/         [#######---]  67%  38G  ram  [###-------]  32% 1.2G/3.8G  sshd     running
/home     [#########-]  91% 4.0G  swap [----------]   1% 1.0M/100M  httpd   inactive
/boot/efi [#---------]  13% 222M  cache 1.1G  buffers 28M           22/tcp listening
                                                                    80/tcp    closed
"
        );
    }

    #[test]
    fn narrow_screens_use_two_then_one_column() {
        let report = report();
        let two = plain(&report, 80);
        // SERVICES goes under DISKS.
        assert!(
            two.contains("\nDISKS                             MEMORY\n"),
            "{two}"
        );
        assert!(
            two.contains(
                "\n/boot/efi [#---------]  13% 222M  cache 1.1G  buffers 28M\nSERVICES\nsshd "
            ),
            "{two}"
        );
        let one = plain(&report, 60);
        let titles: Vec<&str> = one
            .lines()
            .filter(|l| ["DISKS", "MEMORY", "SERVICES"].contains(l))
            .collect();
        assert_eq!(titles, ["DISKS", "MEMORY", "SERVICES"], "{one}");
    }

    #[test]
    fn columns_with_nothing_to_show_are_hidden() {
        // B13: nothing watched → no SERVICES column (not an empty block).
        let mut report = report();
        section_mut(&mut report, SectionId::Services).items.clear();
        section_mut(&mut report, SectionId::Ports).items.clear();
        let out = plain(&report, 100);
        assert!(!out.contains("SERVICES") && !out.contains("PORTS"), "{out}");
        // Only ports watched: the column is titled after them.
        let mut report = self::report();
        section_mut(&mut report, SectionId::Services).items.clear();
        let out = plain(&report, 100);
        assert!(out.contains("  PORTS\n"), "{out}");
        assert!(out.contains("  22/tcp listening\n"), "{out}");
        // A section that failed is shown, as unknown.
        let mut report = self::report();
        *section_mut(&mut report, SectionId::Disks) = Section::failed(SectionId::Disks, "timeout");
        let out = plain(&report, 100);
        assert!(out.contains("\n? timeout "), "{out}");
    }

    #[test]
    fn rows_past_max_rows_are_summarised() {
        // B13: rows after `max_rows` used to vanish without notice.
        let mut report = report();
        let disks = section_mut(&mut report, SectionId::Disks);
        disks.items = (0..12)
            .map(|i| Item::new(format!("/srv/{i}"), usage(GIB, 4 * GIB)))
            .collect();
        disks
            .items
            .push(Item::new("/srv/full", usage(4 * GIB, 4 * GIB)));
        crate::eval::evaluate(&mut report.sections, &Thresholds::default());
        let out = plain(&report, 100);
        let rows: Vec<&str> = out
            .lines()
            .skip_while(|l| !l.starts_with("DISKS"))
            .skip(1)
            .map(|l| l.get(..32).unwrap_or(l).trim_end())
            .collect();
        assert_eq!(rows.len(), 8, "{out}");
        assert_eq!(rows.get(6), Some(&"/srv/6    [###-------]  25% 4.0G"));
        assert_eq!(rows.get(7), Some(&"+6 more"));
        // The hidden full disk still makes the summary red, and the alert
        // line names it.
        let coloured = text(&report, 100, Icons::Ascii, true);
        assert!(coloured.contains("\x1b[31m+6 more\x1b[0m"), "{coloured}");
        assert!(out.contains("!! /srv/full 100%"), "{out}");
        // One row allowed: only the summary.
        let display = Display::default();
        let one_row = render(
            &report,
            &TextOptions {
                width: 100,
                max_rows: 1,
                header: &[],
                columns: &[Column::Disks],
                glyphs: Glyphs::new(Icons::Ascii, OutputCharset::Utf8),
                palette: Palette::new(false),
                charset: OutputCharset::Utf8,
            },
        );
        assert_eq!(one_row, "DISKS\n+13 more\n");
        assert_eq!(display.max_rows, 8);
    }

    #[test]
    fn long_labels_are_cut_in_the_middle() {
        // B14: a long mount point used to push its row out of alignment.
        let mut report = report();
        section_mut(&mut report, SectionId::Disks).items = vec![
            Item::new("/", usage(GIB, 4 * GIB)),
            Item::new(
                "/var/lib/docker/overlay2/0123456789abcdef/merged",
                usage(GIB, 4 * GIB),
            ),
        ];
        let out = plain(&report, 100);
        let rows: Vec<&str> = out.lines().filter(|l| l.contains("25%")).collect();
        assert_eq!(rows.len(), 2, "{out}");
        for row in &rows {
            assert_eq!(row.find('['), Some(26), "{row}");
            assert!(row.chars().count() <= 100, "{row}");
        }
        assert!(out.contains("\n/var/lib/doc~bcdef/merged [###"), "{out}");
    }

    #[test]
    fn alert_line_only_when_something_is_wrong() {
        let mut report = report();
        for id in [SectionId::Disks, SectionId::Services, SectionId::Ports] {
            section_mut(&mut report, id).items.truncate(1);
        }
        let out = plain(&report, 100);
        assert!(!out.contains("!!"), "{out}");
        report.meta.config_error = Some("bad".into());
        let out = plain(&report, 100);
        assert!(
            out.contains("\n!! config error (motd-rs --check-config)\n"),
            "{out}"
        );
        // Alerts flow onto more lines instead of being cut.
        let out = plain(&self::report(), 40);
        assert!(
            out.contains("\n!! /home 91%   !! httpd inactive\n!! 80/tcp closed\n"),
            "{out}"
        );
    }

    #[test]
    fn inodes_only_in_the_alert_line_when_critical() {
        let mut report = report();
        let disks = section_mut(&mut report, SectionId::Disks);
        disks.items.truncate(1);
        disks.items.push(Item::new(
            "/",
            Value::Inodes {
                used: 5,
                total: 100,
            },
        ));
        crate::eval::evaluate(&mut report.sections, &Thresholds::default());
        let quiet = plain(&report, 100);
        assert!(!quiet.contains("inodes"), "{quiet}");
        // One disk row only: the inode row is not a grid row.
        assert_eq!(
            quiet.lines().filter(|l| l.starts_with("/ ")).count(),
            1,
            "{quiet}"
        );

        let disks = section_mut(&mut report, SectionId::Disks);
        if let Some(item) = disks.items.last_mut() {
            item.value = Value::Inodes {
                used: 95,
                total: 100,
            };
        }
        crate::eval::evaluate(&mut report.sections, &Thresholds::default());
        let out = plain(&report, 100);
        assert!(out.contains("!! / inodes 95%   !! httpd"), "{out}");
        let mut grid = out.lines().skip_while(|l| !l.starts_with("DISKS"));
        assert!(grid.all(|l| !l.contains("inodes")), "{out}");
    }

    #[test]
    fn host_line_puts_the_time_at_the_right_edge() {
        let report = report();
        let out = plain(&report, 140);
        let first = out.lines().next().unwrap();
        assert_eq!(first.chars().count(), 140);
        assert!(first.ends_with("  Tue 24 Nov 10:26 CET"));
        // No room left on the host line: the time goes below, still right.
        let out = plain(&report, 60);
        let lines: Vec<&str> = out.lines().take(3).collect();
        assert_eq!(
            lines,
            [
                "raspberrypi  Debian GNU/Linux 13 (trixie)",
                "6.12.20-v8 aarch64  up 19d 0h26m        Tue 24 Nov 10:26 CET",
                "net eth0 192.0.2.4 2001:db8::4  users 1 (2 sessions)",
            ]
        );
    }

    #[test]
    fn unreadable_values_show_a_question_mark() {
        let mut report = report();
        report.host = Host {
            hostname: None,
            os: None,
            kernel: None,
            arch: None,
            uptime_secs: None,
            local_time: None,
        };
        *section_mut(&mut report, SectionId::Network) =
            Section::failed(SectionId::Network, "timeout");
        section_mut(&mut report, SectionId::Load).items = vec![
            Item::new(load_items::LOAD, Value::Missing),
            Item::new(load_items::PROCS, Value::Missing),
        ];
        section_mut(&mut report, SectionId::Memory).items = vec![
            Item::new(memory_items::RAM, Value::Missing),
            Item::new(memory_items::SWAP, usage(0, 0)),
            Item::new(memory_items::CACHE, Value::Missing),
        ];
        let out = plain(&report, 100);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.first(), Some(&"?"));
        assert_eq!(
            lines.get(1),
            Some(&"net ?  users 1 (2 sessions)  procs ?  load ?")
        );
        assert!(out.contains("  ram  ?    "), "{out}");
        assert!(out.contains("  swap none  "), "{out}");
    }

    #[test]
    fn system_strings_are_sanitised() {
        let mut report = report();
        section_mut(&mut report, SectionId::Disks).items =
            vec![Item::new("/mnt/\u{1b}[31mx", usage(GIB, 4 * GIB))];
        report.host.os = Some("Débian".into());
        let out = plain(&report, 100);
        assert!(out.contains("\n/mnt/?[31mx [###"), "{out}");
        assert!(!out.contains('\x1b'));
        let display = Display::default();
        let ascii = render(
            &report,
            &TextOptions {
                width: 100,
                max_rows: 8,
                header: &display.header,
                columns: &display.columns,
                glyphs: Glyphs::new(Icons::Nerd, OutputCharset::Ascii),
                palette: Palette::new(false),
                charset: OutputCharset::Ascii,
            },
        );
        assert!(ascii.contains("  Debian  "), "{ascii}");
        assert!(ascii.is_ascii(), "{ascii}");
    }

    #[test]
    fn no_line_is_ever_wider_than_the_width() {
        let mut crowded = report();
        crowded.meta.config_error = Some("bad".into());
        section_mut(&mut crowded, SectionId::Services)
            .items
            .push(Item::new(
                "a-very-long-unit-name-that-never-fits.service",
                Value::Missing,
            ));
        for report in [report(), crowded] {
            for width in 20..=300 {
                for icons in [Icons::Ascii, Icons::Nerd] {
                    let coloured = text(&report, width, icons, true);
                    let out = text(&report, width, icons, false);
                    assert_eq!(strip(&coloured), out, "colour changes only escapes");
                    for line in out.lines() {
                        assert!(line.chars().count() <= width, "{width}: {line:?}");
                        assert_eq!(line.trim_end(), line, "{width}: trailing spaces");
                        assert!(!line.is_empty(), "{width}: blank line");
                    }
                    if icons == Icons::Ascii {
                        assert!(out.is_ascii(), "{width}");
                    }
                }
            }
        }
    }

    #[test]
    fn nerd_icons_never_move_the_grid() {
        let report = report();
        for width in [40, 60, 80, 100, 140] {
            let grid = |icons| {
                let out = text(&report, width, icons, false);
                out.lines()
                    .skip_while(|l| !l.contains("DISKS"))
                    .map(|l| {
                        let mut l = l.to_owned();
                        for (glyph, word) in [
                            ("\u{f0a0} DISKS", "DISKS  "),
                            ("\u{f2db} MEMORY", "MEMORY  "),
                            ("\u{f085} SERVICES", "SERVICES  "),
                        ] {
                            l = l.replace(glyph, word);
                        }
                        l.trim_end().to_owned()
                    })
                    .collect::<Vec<_>>()
            };
            let ascii = grid(Icons::Ascii);
            assert_ne!(ascii.len(), 0);
            // Titles are two cells wider in nerd mode (glyph + space), so a
            // column can be: compare once the glyph slot is turned back
            // into two spaces after the word.
            let nerd = grid(Icons::Nerd);
            assert_eq!(nerd.len(), ascii.len(), "{width}");
            for (n, a) in nerd.iter().zip(&ascii) {
                assert_eq!(n.replace(' ', ""), a.replace(' ', ""), "{width}");
            }
        }
    }

    #[test]
    fn cut_lines_keep_icon_slots_whole() {
        let mut line = Line::new();
        line.plain("abc")
            .icon(
                Glyphs::new(Icons::Nerd, OutputCharset::Utf8),
                Icon::Net,
                Style::Plain,
            )
            .plain("defgh");
        let mut cut = line.clone();
        cut.fit(5);
        assert_eq!(cut.render(Palette::new(false)), "abc~");
        let mut cut = line.clone();
        cut.fit(7);
        assert_eq!(cut.render(Palette::new(false)), "abc\u{f0e8} d~");
        let mut cut = line;
        cut.fit(0);
        assert_eq!(cut.width(), 0);
    }

    #[test]
    fn width_goes_where_it_is_needed() {
        assert_eq!(share_width(&[37, 32, 25], 96), [37, 32, 25]);
        assert_eq!(share_width(&[50, 20], 64), [44, 20]);
        assert_eq!(share_width(&[50, 60], 64), [32, 32]);
        assert_eq!(share_width(&[50, 60, 10], 100), [45, 45, 10]);
        assert_eq!(share_width(&[], 100), Vec::<usize>::new());
    }
}
