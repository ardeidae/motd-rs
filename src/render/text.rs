//! Compact text layout: header lines, alert line, then the column grid.
//!
//! Every line is built as [`Line`]: pieces of text whose width in cells is
//! known before any colour escape is added. Alignment, padding and cutting
//! therefore never have to measure escapes, and no line is ever wider than
//! the requested width.

use crate::config::{AlertItem, Column, HeaderItem};
use crate::model::{
    RebootCause, Report, Section, SectionId, ServiceState, Status, Value, clock_unsynced_secs,
    load_items, memory_items, pressure_items, pressure_percent, temperature_celsius, users_items,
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
/// The most cells a label asks for when its block shares the line with
/// others: one 80-character mount point would otherwise take most of a wide
/// screen and push the next column to the right edge. Longer labels are cut
/// in the middle, unless their block is alone on its line.
const MAX_LABEL: usize = 40;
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
    /// Disk rows before `+N more` (at least 1). Services and ports are
    /// never cut: the user listed them.
    pub disk_rows: usize,
    /// Header parts, in order.
    pub header: &'a [HeaderItem],
    /// Grid columns, in order.
    pub columns: &'a [Column],
    /// Alerts shown in the alert line (the config error always is).
    pub alerts: &'a [AlertItem],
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
            HeaderItem::Temp => parts.extend(temperature_part(report, options)),
            HeaderItem::Pressure => parts.extend(pressure_part(report, options)),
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

/// `temp 48C`, in the colour of its status. `C` and not `°C`: the degree
/// sign is outside 7-bit ASCII, and nerd mode changes only the icons.
/// Nothing without a CPU sensor (no item): a virtual machine shows no empty
/// part.
fn temperature_part(report: &Report, options: &TextOptions<'_>) -> Option<Line> {
    let section = report.section(SectionId::Temperature)?;
    let mut line = Line::new();
    line.icon(options.glyphs, Icon::Temp, Style::Plain);
    if section.error.is_some() {
        line.unknown();
        return Some(line);
    }
    let item = section.items.first()?;
    match item.value {
        Value::Temperature { millicelsius } => line.status(
            item.status,
            format!("{}C", temperature_celsius(millicelsius)),
        ),
        _ => line.unknown(),
    };
    Some(line)
}

/// `psi cpu 15% mem 1% io 0%`, each percentage in the colour of its
/// status. Nothing without PSI (no item): an old or RHEL kernel shows no
/// empty part.
fn pressure_part(report: &Report, options: &TextOptions<'_>) -> Option<Line> {
    let section = report.section(SectionId::Pressure)?;
    let mut line = Line::new();
    line.icon(options.glyphs, Icon::Pressure, Style::Plain);
    if section.error.is_some() {
        line.unknown();
        return Some(line);
    }
    if section.items.is_empty() {
        return None;
    }
    for (index, item) in section.items.iter().enumerate() {
        if index > 0 {
            line.plain(" ");
        }
        // `memory` is the JSON key; `mem` keeps the part short.
        let name = match item.label.as_str() {
            pressure_items::MEMORY => "mem",
            other => other,
        };
        line.plain(format!("{name} "));
        match item.value {
            Value::Pressure { some_avg10 } => {
                line.status(item.status, format!("{}%", pressure_percent(some_avg10)))
            }
            _ => line.unknown(),
        };
    }
    Some(line)
}

/// What is wrong and has no row on screen: the config error, the reboot
/// alert and the clock alert from the warning level, then what is critical. The grid already shows its
/// own problems in colour, so they are not repeated here. That leaves the
/// degraded RAID arrays (`!! md1 raid1 degraded 1/2`), the failed units
/// nobody watches (`!! 2 failed units: backup, mnt-nas.mount`), a clock that
/// NTP no longer corrects (`!! clock not synchronised`), the inodes, which
/// have no grid row (they would double the disk rows for a number that is
/// nearly always low): `!! /var inodes 95%`, and the critical rows of a section whose
/// column is not in `display.columns` (`!! nginx failed`). Rows folded into
/// `+N more` are not listed: `disks.max_rows` is the user's to size, and the
/// summary takes their colour.
fn alerts(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let mut parts = Vec::new();
    if report.meta.config_error.is_some() {
        let mut line = Line::new();
        line.icon(options.glyphs, Icon::Alert, Style::Status(Status::Warn))
            .plain(CONFIG_ALERT);
        parts.push(line);
    }
    let on = |alert| options.alerts.contains(&alert);
    if on(AlertItem::Reboot) {
        parts.extend(reboot_alert(report, options));
    }
    if on(AlertItem::Raid) {
        parts.extend(raid_alerts(report, options));
    }
    if on(AlertItem::FailedUnits) {
        parts.extend(failed_units_alert(report, options));
    }
    if on(AlertItem::Clock) {
        parts.extend(clock_alert(report, options));
    }
    let grid = [
        (SectionId::Disks, Column::Disks),
        (SectionId::Memory, Column::Memory),
        (SectionId::Services, Column::Services),
        (SectionId::Ports, Column::Ports),
    ];
    for (id, column) in grid {
        let Some(section) = report.section(id) else {
            continue;
        };
        let shown = options.columns.contains(&column);
        for item in section.items.iter().filter(|i| i.status == Status::Crit) {
            let (what, value) = match &item.value {
                Value::Inodes { .. } if !on(AlertItem::Inodes) => continue,
                Value::Inodes { used, total } => ("inodes ", format_percent(*used, *total)),
                _ if shown => continue,
                Value::Usage { used, total } => ("", format_percent(*used, *total)),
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

/// `!! reboot required`, once however many reasons there are, the marker in
/// the colour of the worst one; `(running kernel removed)` added when that is
/// one of them, since it is the urgent case. Nothing when no reboot is
/// needed, nor when the check could not be made (`?` items, a timeout): a
/// failed check is not a reason to reboot, and the JSON output carries it.
fn reboot_alert(report: &Report, options: &TextOptions<'_>) -> Option<Line> {
    let section = report.section(SectionId::Reboot)?;
    let reasons: Vec<_> = section
        .items
        .iter()
        .filter_map(|item| match &item.value {
            Value::Reboot(cause) => Some((cause, item.status)),
            _ => None,
        })
        .collect();
    if reasons.is_empty() {
        return None;
    }
    let status = Status::worst(reasons.iter().map(|&(_, status)| status));
    let mut line = Line::new();
    line.icon(options.glyphs, Icon::Alert, Style::Status(status))
        .plain("reboot required");
    if reasons
        .iter()
        .any(|(cause, _)| matches!(cause, RebootCause::KernelRemoved))
    {
        line.plain(" (running kernel removed)");
    }
    Some(line)
}

/// `!! md1 raid1 degraded 1/2` for each degraded array (`1/2`: working
/// devices out of the array's). Nothing for an array that could not be
/// read: the JSON output carries the `?`.
fn raid_alerts(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let Some(section) = report.section(SectionId::Raid) else {
        return Vec::new();
    };
    section
        .items
        .iter()
        .filter(|item| item.status == Status::Crit)
        .filter_map(|item| match &item.value {
            Value::Raid {
                level,
                disks,
                working,
            } => {
                let mut line = Line::new();
                line.icon(options.glyphs, Icon::Alert, Style::Status(item.status))
                    .plain(format!(
                        "{} {} ",
                        sanitize(&item.label, options.charset),
                        sanitize(level, options.charset)
                    ))
                    .status(item.status, format!("degraded {working}/{disks}"));
                Some(line)
            }
            _ => None,
        })
        .collect()
}

/// `!! 2 failed units: backup, mnt-nas.mount`: every failed unit that has
/// no row of its own, in one line (it is cut at the screen's edge, the
/// count first so that it is never lost). A watched unit that failed is
/// left out: its services row is red, or is already an alert of its own
/// when the column is not shown. Nothing when the list could not be read:
/// the JSON output carries the error.
fn failed_units_alert(report: &Report, options: &TextOptions<'_>) -> Option<Line> {
    let section = report.section(SectionId::FailedUnits)?;
    let watched = report.section(SectionId::Services);
    let failed = Value::State(ServiceState::Failed);
    let names: Vec<String> = section
        .items
        .iter()
        .filter(|item| item.value == failed)
        .filter(|item| {
            !watched.is_some_and(|services| {
                services
                    .items
                    .iter()
                    .any(|row| row.label == item.label && row.value == failed)
            })
        })
        .map(|item| sanitize(&item.label, options.charset))
        .collect();
    if names.is_empty() {
        return None;
    }
    let count = match names.len() {
        1 => "1 failed unit".to_owned(),
        n => format!("{n} failed units"),
    };
    let mut line = Line::new();
    line.icon(options.glyphs, Icon::Alert, Style::Status(Status::Crit))
        .status(Status::Crit, count)
        .plain(format!(": {}", names.join(", ")));
    Some(line)
}

/// `!! clock not synchronised` when the clock is not synchronised (red: never
/// since boot, or no correction for about 9 h), `for about 3h` added when it
/// was and is drifting since (yellow). Nothing when it is fine, nor when the
/// state could not be read: the JSON output carries the error.
fn clock_alert(report: &Report, options: &TextOptions<'_>) -> Option<Line> {
    let item = report
        .section(SectionId::Clock)?
        .items
        .iter()
        .find(|item| matches!(item.status, Status::Warn | Status::Crit))?;
    let Value::Clock { max_error_us } = item.value else {
        return None;
    };
    let mut line = Line::new();
    line.icon(options.glyphs, Icon::Alert, Style::Status(item.status))
        .plain("clock ")
        .status(item.status, "not synchronised");
    if item.status == Status::Warn {
        line.plain(format!(
            " for about {}",
            format_drift(clock_unsynced_secs(max_error_us))
        ));
    }
    Some(line)
}

/// A time without NTP correction, coarse because it is an estimate: whole
/// hours (`3h`), or minutes under an hour (`40m`) for a warning level set
/// below 2 s.
fn format_drift(secs: u64) -> String {
    match secs / 3600 {
        0 => format!("{}m", secs / 60),
        hours => format!("{hours}h"),
    }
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
    /// Rows shown before `+N more`.
    max_rows: usize,
}

/// The grid: each configured column with something to show, as many side
/// by side as the width allows, the others on further rows of blocks
/// (SERVICES and PORTS under DISKS and MEMORY in 2 columns). Every row of
/// blocks starts below the tallest block of the row above, so titles line up.
fn grid_lines(report: &Report, options: &TextOptions<'_>) -> Vec<Line> {
    let blocks: Vec<Block> = options
        .columns
        .iter()
        .filter_map(|column| block(report, *column, options))
        .collect();
    let natural: Vec<usize> = blocks.iter().map(|b| natural_width(b, options)).collect();
    let count = column_count(&natural, options.width);
    if count == 0 {
        return Vec::new();
    }
    // A single column has the line to itself: no label needs to be capped
    // for a neighbour's sake.
    let widths = if count == 1 {
        vec![options.width]
    } else {
        share_width(
            &column_needs(&natural, count),
            options.width.saturating_sub(GAP * (count - 1)),
        )
    };
    let mut starts = Vec::with_capacity(count);
    let mut start = 0;
    for width in &widths {
        starts.push(start);
        start += width + GAP;
    }
    let mut lines = Vec::new();
    for row in blocks.chunks(count) {
        let columns: Vec<Vec<Line>> = row
            .iter()
            .zip(&widths)
            .map(|(block, width)| block_lines(block, *width, options))
            .collect();
        let height = columns.iter().map(Vec::len).max().unwrap_or(0);
        for index in 0..height {
            let cells: Vec<Option<&Line>> = columns.iter().map(|c| c.get(index)).collect();
            // Padding only up to the last column with something on this line:
            // no trailing spaces.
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
    }
    lines
}

/// How many blocks go side by side, for blocks that would like `natural`
/// cells each: the most that fit, either in fixed 32-cell columns (labels
/// may then be cut) or at their natural width. Rows of blocks are kept even:
/// 4 blocks go 4, 2 + 2 or 1 per row, never 3 + 1. 0 when there is no block.
fn column_count(natural: &[usize], width: usize) -> usize {
    let blocks = natural.len();
    (1..=blocks)
        .rev()
        .filter(|&count| blocks.div_ceil(blocks.div_ceil(count)) == count)
        .find(|&count| {
            let gaps = GAP * (count - 1);
            width >= count * COLUMN_WIDTH + gaps
                || column_needs(natural, count).iter().sum::<usize>() + gaps <= width
        })
        .unwrap_or(0)
}

/// The width each of `count` columns needs: the widest of its blocks, block
/// `i` going to column `i % count`.
fn column_needs(natural: &[usize], count: usize) -> Vec<usize> {
    let mut needs = vec![0; count];
    for (index, need) in natural.iter().enumerate() {
        if let Some(column) = needs.get_mut(index % count.max(1)) {
            *column = (*column).max(*need);
        }
    }
    needs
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
    /// The rows shown and the rows replaced by `+N more` (empty when all
    /// fit), each in their original order. Past `max_rows` rows the summary
    /// takes the place of the last row, and the rows kept are the worst ones
    /// first: a problem is never hidden behind rows that are fine.
    fn split(&self) -> (Vec<&Row>, Vec<&Row>) {
        let max_rows = self.max_rows;
        if self.rows.len() <= max_rows {
            return (self.rows.iter().collect(), Vec::new());
        }
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        order.sort_by_key(|&i| {
            let status = self.rows.get(i).map_or(Status::Ok, Row::status);
            (std::cmp::Reverse(status), i)
        });
        let mut keep = vec![false; self.rows.len()];
        for &i in order.iter().take(max_rows.saturating_sub(1)) {
            if let Some(kept) = keep.get_mut(i) {
                *kept = true;
            }
        }
        let (mut shown, mut hidden) = (Vec::new(), Vec::new());
        for (row, kept) in self.rows.iter().zip(keep) {
            if kept {
                shown.push(row);
            } else {
                hidden.push(row);
            }
        }
        (shown, hidden)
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
fn block(report: &Report, column: Column, options: &TextOptions<'_>) -> Option<Block> {
    let charset = options.charset;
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
                max_rows: options.disk_rows.max(1),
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
                max_rows: usize::MAX,
            })
        }
        Column::Services => {
            let section = shown(SectionId::Services)?;
            Some(state_block(Icon::Services, "SERVICES", section, charset))
        }
        Column::Ports => {
            let section = shown(SectionId::Ports)?;
            Some(state_block(Icon::Ports, "PORTS", section, charset))
        }
    }
}

/// A column of state rows (services, ports).
fn state_block(
    icon: Icon,
    title: &'static str,
    section: &Section,
    charset: OutputCharset,
) -> Block {
    Block {
        icon,
        title,
        status: section.status,
        rows: state_rows(section, charset),
        align_right: true,
        max_rows: usize::MAX,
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
        layout.label_width.min(MAX_LABEL) + 1 + layout.value_width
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
    let (_, hidden) = block.split();
    let more = if hidden.is_empty() {
        0
    } else {
        more_text(hidden.len()).len()
    };
    pairs.max(free).max(title).max(more)
}

/// The title line and the rows of `block`, each at most `width` cells.
/// Past `max_rows` rows, the last shown row is `+N more`, in the colour of
/// the worst hidden row (see [`Block::split`]).
fn block_lines(block: &Block, width: usize, options: &TextOptions<'_>) -> Vec<Line> {
    let mut title = Line::new();
    title
        .icon(options.glyphs, block.icon, Style::Status(block.status))
        .status(block.status, block.title);
    title.fit(width);

    let layout = Layout::new(block, width);
    let (shown, hidden) = block.split();
    let mut lines = vec![title];
    for row in shown {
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
    if !hidden.is_empty() {
        let worst = Status::worst(hidden.iter().map(|row| row.status()));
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
    use crate::config::{Disks, Display, Icons, Thresholds};
    use crate::model::{Host, Item, Meta, RebootCause, ServiceState, temperature_items};

    const GIB: u64 = 1 << 30;

    const ALL_ALERTS: &[AlertItem] = &[
        AlertItem::Reboot,
        AlertItem::Raid,
        AlertItem::FailedUnits,
        AlertItem::Clock,
        AlertItem::Inodes,
    ];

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
                disk_rows: usize::from(Disks::default().max_rows),
                header: &display.header,
                columns: &display.columns,
                alerts: &display.alerts,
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
DISKS                             MEMORY                            SERVICES        PORTS
/         [#######---]  67%  38G  ram  [###-------]  32% 1.2G/3.8G  sshd   running  22/tcp listening
/home     [#########-]  91% 4.0G  swap [----------]   1% 1.0M/100M  httpd inactive  80/tcp    closed
/boot/efi [#---------]  13% 222M  cache 1.1G  buffers 28M
"
        );
    }

    #[test]
    fn narrow_screens_use_two_then_one_column() {
        let report = report();
        // 4 blocks never go 3 + 1: 2 rows of 2, titles lined up.
        let two = plain(&report, 80);
        assert!(
            two.ends_with(
                "\
DISKS                             MEMORY
/         [#######---]  67%  38G  ram  [###-------]  32% 1.2G/3.8G
/home     [#########-]  91% 4.0G  swap [----------]   1% 1.0M/100M
/boot/efi [#---------]  13% 222M  cache 1.1G  buffers 28M
SERVICES                          PORTS
sshd   running                    22/tcp listening
httpd inactive                    80/tcp    closed
"
            ),
            "{two}"
        );
        let one = plain(&report, 60);
        let titles: Vec<&str> = one
            .lines()
            .filter(|l| ["DISKS", "MEMORY", "SERVICES", "PORTS"].contains(l))
            .collect();
        assert_eq!(titles, ["DISKS", "MEMORY", "SERVICES", "PORTS"], "{one}");
    }

    #[test]
    fn columns_go_side_by_side_when_their_content_fits() {
        // Short labels: 4 columns from 100 cells, below the 4 x 32 + 6 of
        // fixed columns.
        let report = report();
        let out = plain(&report, 100);
        assert!(out.contains("  SERVICES        PORTS\n"), "{out}");
        let out = plain(&report, 99);
        assert!(out.contains("\nSERVICES  "), "{out}");
        // 3 blocks in 2 columns: the third goes under the first.
        let mut report = self::report();
        section_mut(&mut report, SectionId::Ports).items.clear();
        let out = plain(&report, 80);
        assert!(out.contains("\nDISKS   "), "{out}");
        assert!(
            out.ends_with("\nSERVICES\nsshd   running\nhttpd inactive\n"),
            "{out}"
        );
    }

    #[test]
    fn columns_with_nothing_to_show_are_hidden() {
        // B13: nothing watched → no SERVICES column (not an empty block).
        let mut report = report();
        section_mut(&mut report, SectionId::Services).items.clear();
        section_mut(&mut report, SectionId::Ports).items.clear();
        let out = plain(&report, 100);
        assert!(!out.contains("SERVICES") && !out.contains("PORTS"), "{out}");
        // Only ports watched: no SERVICES column, the PORTS one is shown.
        let mut report = self::report();
        section_mut(&mut report, SectionId::Services).items.clear();
        let out = plain(&report, 100);
        assert!(
            !out.contains("SERVICES") && out.contains("  PORTS\n"),
            "{out}"
        );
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
        // The full disk, last in the list, is kept rather than hidden: the
        // rows summarised are the ones that are fine.
        assert_eq!(rows.get(5), Some(&"/srv/5    [###-------]  25% 4.0G"));
        assert_eq!(rows.get(6), Some(&"/srv/full [##########] 100% 4.0G"));
        assert_eq!(rows.get(7), Some(&"+6 more"));
        let coloured = text(&report, 100, Icons::Ascii, true);
        assert!(coloured.contains("\n+6 more"), "{coloured}");
        // Shown in its column: not repeated in the alert line.
        assert!(!out.contains("!!"), "{out}");
        // More problems than rows: the summary takes the colour of the worst
        // hidden one.
        let disks = section_mut(&mut report, SectionId::Disks);
        for item in &mut disks.items {
            item.value = usage(4 * GIB, 4 * GIB);
        }
        crate::eval::evaluate(&mut report.sections, &Thresholds::default());
        let coloured = text(&report, 100, Icons::Ascii, true);
        assert!(coloured.contains("\x1b[31m+6 more\x1b[0m"), "{coloured}");
        // One row allowed: only the summary.
        let one_row = render(
            &report,
            &TextOptions {
                width: 100,
                disk_rows: 1,
                header: &[],
                columns: &[Column::Disks],
                alerts: ALL_ALERTS,
                glyphs: Glyphs::new(Icons::Ascii, OutputCharset::Utf8),
                palette: Palette::new(false),
                charset: OutputCharset::Utf8,
            },
        );
        assert_eq!(one_row, "DISKS\n+13 more\n");
        assert_eq!(Disks::default().max_rows, 8);
    }

    #[test]
    fn watched_services_and_ports_are_never_summarised() {
        // The user listed them: all are shown, whatever `disks.max_rows`.
        let mut report = report();
        let services = section_mut(&mut report, SectionId::Services);
        services.items = (0..12)
            .map(|i| Item::new(format!("unit{i}"), Value::State(ServiceState::Running)))
            .collect();
        let out = render(
            &report,
            &TextOptions {
                width: 100,
                disk_rows: 2,
                header: &[],
                columns: &[Column::Services],
                alerts: ALL_ALERTS,
                glyphs: Glyphs::new(Icons::Ascii, OutputCharset::Utf8),
                palette: Palette::new(false),
                charset: OutputCharset::Utf8,
            },
        );
        assert_eq!(out.lines().count(), 13, "{out}");
        assert!(!out.contains("more"), "{out}");
    }

    #[test]
    fn long_labels_are_cut_in_the_middle() {
        // B14: a long mount point used to push its row out of alignment.
        // Without ports, 3 columns at 100: the disks get a third of the width.
        let mut report = report();
        section_mut(&mut report, SectionId::Ports).items.clear();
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
            assert_eq!(row.find('['), Some(28), "{row}");
            assert!(row.chars().count() <= 100, "{row}");
        }
        assert!(out.contains("\n/var/lib/dock~abcdef/merged [###"), "{out}");
    }

    #[test]
    fn one_long_label_does_not_take_the_line() {
        // An 80-character mount point used to make DISKS ~110 cells wide at
        // 140 columns, pushing MEMORY to the right edge.
        let long = format!("/srv/{}", "a".repeat(75));
        let mut report = report();
        section_mut(&mut report, SectionId::Services).items.clear();
        section_mut(&mut report, SectionId::Ports).items.clear();
        section_mut(&mut report, SectionId::Disks).items = vec![
            Item::new("/", usage(GIB, 4 * GIB)),
            Item::new(long.as_str(), usage(GIB, 4 * GIB)),
        ];
        let out = plain(&report, 140);
        let title = out.lines().find(|l| l.starts_with("DISKS")).unwrap_or("");
        assert_eq!(
            title.find("MEMORY"),
            Some(MAX_LABEL + 1 + usage_width(false, true) + GAP),
            "{out}"
        );
        // Alone on its line, the block still shows the whole label.
        section_mut(&mut report, SectionId::Memory).items.clear();
        let out = plain(&report, 140);
        assert!(out.contains(&format!("\n{long} [###")), "{out}");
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
    }

    #[test]
    fn reboot_alert_once_in_the_colour_of_the_worst_reason() {
        let mut report = report();
        let reason = |label: &str, cause, status| {
            let mut item = Item::new(label, Value::Reboot(cause));
            item.status = status;
            item
        };
        let newer = || RebootCause::NewerKernel {
            installed: "6.8.0-1068-raspi".into(),
        };
        let requested = || RebootCause::Requested { packages: vec![] };

        report
            .sections
            .push(Section::new(SectionId::Reboot, Vec::new()));
        assert!(!plain(&report, 100).contains("reboot"));

        section_mut(&mut report, SectionId::Reboot).items = vec![
            reason("packages", requested(), Status::Warn),
            reason("kernel", newer(), Status::Warn),
        ];
        let out = plain(&report, 100);
        assert_eq!(out.matches("reboot").count(), 1, "{out}");
        assert!(out.contains("\n!! reboot required\n"), "{out}");
        let colour = |status| Palette::new(true).status(status, "!! ");
        assert!(text(&report, 100, Icons::Ascii, true).contains(&colour(Status::Warn)));

        section_mut(&mut report, SectionId::Reboot).items = vec![
            reason("packages", requested(), Status::Warn),
            reason("kernel", RebootCause::KernelRemoved, Status::Crit),
        ];
        let out = plain(&report, 100);
        assert!(
            out.contains("\n!! reboot required (running kernel removed)\n"),
            "{out}"
        );
        assert!(text(&report, 100, Icons::Ascii, true).contains(&colour(Status::Crit)));

        // A check that could not be made is not a reason to reboot.
        section_mut(&mut report, SectionId::Reboot).items =
            vec![Item::new("kernel", Value::Missing)];
        assert!(!plain(&report, 100).contains("reboot"));
        *section_mut(&mut report, SectionId::Reboot) =
            Section::failed(SectionId::Reboot, "timeout");
        assert!(!plain(&report, 100).contains("reboot"));
    }

    #[test]
    fn raid_alert_for_each_degraded_array() {
        let mut report = report();
        let array = |name: &str, working, status| {
            let mut item = Item::new(
                name,
                Value::Raid {
                    level: "raid1".into(),
                    disks: 2,
                    working,
                },
            );
            item.status = status;
            item
        };
        report
            .sections
            .push(Section::new(SectionId::Raid, Vec::new()));
        assert!(!plain(&report, 100).contains("degraded"));

        section_mut(&mut report, SectionId::Raid).items = vec![
            array("md0", 2, Status::Ok),
            array("md1", 1, Status::Crit),
            array("md\u{1b}2", 0, Status::Crit),
            Item::new("md3", Value::Missing),
        ];
        let out = plain(&report, 100);
        assert!(!out.contains("md0"), "{out}");
        assert!(!out.contains("md3"), "{out}");
        assert!(out.contains("!! md1 raid1 degraded 1/2"), "{out}");
        assert!(out.contains("!! md?2 raid1 degraded 0/2"), "{out}");
        let coloured = text(&report, 100, Icons::Ascii, true);
        assert!(
            coloured.contains(&Palette::new(true).status(Status::Crit, "degraded 1/2")),
            "{coloured}"
        );

        *section_mut(&mut report, SectionId::Raid) = Section::failed(SectionId::Raid, "timeout");
        assert!(!plain(&report, 100).contains("degraded"));
    }

    #[test]
    fn failed_units_alert_leaves_out_watched_units() {
        let mut report = report();
        let failed = |name: &str| {
            let mut item = Item::new(name, Value::State(ServiceState::Failed));
            item.status = Status::Crit;
            item
        };
        report
            .sections
            .push(Section::new(SectionId::FailedUnits, Vec::new()));
        assert!(!plain(&report, 100).contains("failed unit"));

        // httpd is watched and red in its column: not repeated.
        section_mut(&mut report, SectionId::Services).items[1] = failed("httpd");
        section_mut(&mut report, SectionId::FailedUnits).items = vec![
            failed("backup"),
            failed("httpd"),
            failed("mnt-nas.mount"),
            failed("bad\u{1b}name"),
        ];
        let out = plain(&report, 120);
        assert!(
            out.contains("!! 3 failed units: backup, mnt-nas.mount, bad?name\n"),
            "{out}"
        );
        assert!(!out.contains("httpd failed"), "{out}");
        let coloured = text(&report, 120, Icons::Ascii, true);
        assert!(
            coloured.contains(&Palette::new(true).status(Status::Crit, "3 failed units")),
            "{coloured}"
        );

        // Without the services column, httpd is an alert of its own, once.
        let out = render(
            &report,
            &TextOptions {
                width: 200,
                disk_rows: 8,
                header: &[HeaderItem::Alerts],
                columns: &[Column::Memory],
                alerts: ALL_ALERTS,
                glyphs: Glyphs::new(Icons::Ascii, OutputCharset::Utf8),
                palette: Palette::new(false),
                charset: OutputCharset::Utf8,
            },
        );
        assert_eq!(out.matches("httpd").count(), 1, "{out}");
        assert!(out.contains("!! httpd failed"), "{out}");

        section_mut(&mut report, SectionId::FailedUnits).items = vec![failed("backup")];
        assert!(plain(&report, 100).contains("!! 1 failed unit: backup\n"));

        *section_mut(&mut report, SectionId::FailedUnits) =
            Section::failed(SectionId::FailedUnits, "bus error");
        assert!(!plain(&report, 100).contains("failed unit"));
    }

    #[test]
    fn clock_alert_red_when_unsynchronised_yellow_with_the_drift() {
        let mut report = report();
        let clock = |max_error_us, status| {
            let mut item = Item::new("sync", Value::Clock { max_error_us });
            item.status = status;
            Section::new(SectionId::Clock, vec![item])
        };
        report.sections.push(clock(250_000, Status::Ok));
        assert!(!plain(&report, 100).contains("clock"));

        *section_mut(&mut report, SectionId::Clock) = clock(6_000_000, Status::Warn);
        let out = plain(&report, 100);
        assert!(
            out.contains("!! clock not synchronised for about 3h\n"),
            "{out}"
        );
        let coloured = text(&report, 100, Icons::Ascii, true);
        assert!(
            coloured.contains(&Palette::new(true).status(Status::Warn, "not synchronised")),
            "{coloured}"
        );

        *section_mut(&mut report, SectionId::Clock) = clock(16_000_000, Status::Crit);
        let out = plain(&report, 100);
        assert!(out.contains("!! clock not synchronised\n"), "{out}");

        *section_mut(&mut report, SectionId::Clock) =
            Section::failed(SectionId::Clock, "unreadable");
        assert!(!plain(&report, 100).contains("clock"));
    }

    #[test]
    fn alerts_left_out_of_the_list_are_hidden_but_not_the_config_error() {
        let mut report = report();
        report.meta.config_error = Some("bad key".into());
        let with = |value, status| {
            let mut item = Item::new("x", value);
            item.status = status;
            item
        };
        report.sections.extend([
            Section::new(
                SectionId::Reboot,
                vec![with(
                    Value::Reboot(RebootCause::Requested {
                        packages: Vec::new(),
                    }),
                    Status::Warn,
                )],
            ),
            Section::new(
                SectionId::Raid,
                vec![with(
                    Value::Raid {
                        level: "raid1".into(),
                        disks: 2,
                        working: 1,
                    },
                    Status::Crit,
                )],
            ),
            Section::new(
                SectionId::FailedUnits,
                vec![with(Value::State(ServiceState::Failed), Status::Crit)],
            ),
            Section::new(
                SectionId::Clock,
                vec![with(
                    Value::Clock {
                        max_error_us: 16_000_000,
                    },
                    Status::Crit,
                )],
            ),
        ]);
        section_mut(&mut report, SectionId::Disks).items.push(with(
            Value::Inodes {
                used: 99,
                total: 100,
            },
            Status::Crit,
        ));
        let alerts = |alerts: &[AlertItem]| {
            render(
                &report,
                &TextOptions {
                    width: 300,
                    disk_rows: 8,
                    header: &[HeaderItem::Alerts],
                    columns: &[],
                    alerts,
                    glyphs: Glyphs::new(Icons::Ascii, OutputCharset::Utf8),
                    palette: Palette::new(false),
                    charset: OutputCharset::Utf8,
                },
            )
        };
        let every = [
            "reboot required",
            "degraded 1/2",
            "1 failed unit",
            "clock not synchronised",
            "x inodes 99%",
        ];
        let out = alerts(ALL_ALERTS);
        assert!(out.contains(CONFIG_ALERT), "{out}");
        for alert in every {
            assert!(out.contains(alert), "{alert}: {out}");
        }
        let out = alerts(&[]);
        assert!(out.contains(CONFIG_ALERT), "{out}");
        for alert in every {
            assert!(!out.contains(alert), "{alert}: {out}");
        }
        for (index, &item) in ALL_ALERTS.iter().enumerate() {
            let out = alerts(&[item]);
            for (other, alert) in every.iter().enumerate() {
                assert_eq!(
                    out.contains(alert),
                    other == index,
                    "{item:?}, {alert}: {out}"
                );
            }
        }
    }

    #[test]
    fn drift_in_hours_or_minutes() {
        assert_eq!(format_drift(0), "0m");
        assert_eq!(format_drift(2_400), "40m");
        assert_eq!(format_drift(3_599), "59m");
        assert_eq!(format_drift(8_000), "2h");
        assert_eq!(format_drift(32_000), "8h");
    }

    #[test]
    fn alert_line_holds_only_what_the_grid_does_not_show() {
        // /home 91%, httpd inactive and 80/tcp closed are red in their
        // columns: not repeated above them.
        let out = plain(&report(), 100);
        assert!(!out.contains("!!"), "{out}");
        // Without their columns, the alert line is the only place left.
        let only_memory = |width| {
            render(
                &report(),
                &TextOptions {
                    width,
                    disk_rows: 8,
                    header: &[HeaderItem::Alerts],
                    columns: &[Column::Memory],
                    alerts: ALL_ALERTS,
                    glyphs: Glyphs::new(Icons::Ascii, OutputCharset::Utf8),
                    palette: Palette::new(false),
                    charset: OutputCharset::Utf8,
                },
            )
        };
        let out = only_memory(100);
        assert!(
            out.starts_with("!! /home 91%   !! httpd inactive   !! 80/tcp closed\nMEMORY\n"),
            "{out}"
        );
        // Alerts flow onto more lines instead of being cut.
        let out = only_memory(40);
        assert!(
            out.starts_with("!! /home 91%   !! httpd inactive\n!! 80/tcp closed\n"),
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
        assert!(out.contains("\n!! / inodes 95%\n"), "{out}");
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
    fn pressure_part_shows_rounded_up_percentages_in_their_colour() {
        let pressure = |some_avg10| Value::Pressure { some_avg10 };
        let mut sections = vec![Section::new(
            SectionId::Pressure,
            vec![
                Item::new(pressure_items::CPU, pressure(1468)),
                Item::new(pressure_items::MEMORY, Value::Missing),
                Item::new(pressure_items::IO, pressure(1)),
            ],
        )];
        crate::eval::evaluate(&mut sections, &Thresholds::default());
        let mut report = report();
        report.sections.extend(sections);
        let out = plain(&report, 140);
        assert_eq!(
            out.lines().nth(1),
            Some(
                "net eth0 192.0.2.4 2001:db8::4  users 1 (2 sessions)  procs 131  \
                 load 0.12 0.08 0.05 /4  psi cpu 15% mem ? io 1%"
            ),
            "{out}"
        );
        // 14.68 % is over the default warning level of 10: yellow.
        let colour = text(&report, 140, Icons::Ascii, true);
        assert!(colour.contains("psi cpu \x1b[33m15%\x1b[0m"), "{colour:?}");
    }

    #[test]
    fn temperature_part_shows_whole_degrees_in_their_colour() {
        let mut sections = vec![Section::new(
            SectionId::Temperature,
            vec![Item::new(
                temperature_items::CPU,
                Value::Temperature {
                    millicelsius: 71_600,
                },
            )],
        )];
        crate::eval::evaluate(&mut sections, &Thresholds::default());
        let mut report = report();
        report.sections.extend(sections);
        let out = plain(&report, 140);
        assert_eq!(
            out.lines().nth(1),
            Some(
                "net eth0 192.0.2.4 2001:db8::4  users 1 (2 sessions)  procs 131  \
                 load 0.12 0.08 0.05 /4  temp 72C"
            ),
            "{out}"
        );
        // Over the default warning level of 70: yellow.
        let colour = text(&report, 140, Icons::Ascii, true);
        assert!(colour.contains("temp \x1b[33m72C\x1b[0m"), "{colour:?}");
    }

    #[test]
    fn temperature_part_is_hidden_without_sensor_and_unknown_when_failed() {
        let mut report = report();
        report
            .sections
            .push(Section::new(SectionId::Temperature, Vec::new()));
        assert!(!plain(&report, 140).contains("temp"));
        section_mut(&mut report, SectionId::Temperature).items =
            vec![Item::new(temperature_items::CPU, Value::Missing)];
        assert!(plain(&report, 140).contains("  temp ?\n"));
        *section_mut(&mut report, SectionId::Temperature) =
            Section::failed(SectionId::Temperature, "timeout");
        assert!(plain(&report, 140).contains("  temp ?\n"));
    }

    #[test]
    fn pressure_part_is_hidden_without_psi_and_unknown_when_failed() {
        let mut report = report();
        report
            .sections
            .push(Section::new(SectionId::Pressure, Vec::new()));
        assert!(!plain(&report, 140).contains("psi"));
        *section_mut(&mut report, SectionId::Pressure) =
            Section::failed(SectionId::Pressure, "timeout");
        assert!(plain(&report, 140).contains("  psi ?\n"));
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
                disk_rows: 8,
                header: &display.header,
                columns: &display.columns,
                alerts: &display.alerts,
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
                            ("\u{f1e6} PORTS", "PORTS  "),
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
