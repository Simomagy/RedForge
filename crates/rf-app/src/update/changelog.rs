//! The changelog, read and drawn: `CHANGELOG.md` (Keep a Changelog) or a
//! release's notes (its version's section), as versions with their
//! Added / Changed / Fixed lists, each list under a coloured label and its
//! lines with their bold, code and links.

use eframe::egui::{self, Color32, FontId, RichText, text::LayoutJob};

use crate::theme;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub version: String,
    pub date: Option<String>,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    /// `Added`, `Fixed`...; empty for lines under no heading.
    pub kind: String,
    pub items: Vec<String>,
}

/// The versions of a Keep a Changelog file, as they come (newest first),
/// `[Unreleased]` left out.
pub fn parse(text: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    // Inside [Unreleased] (or before the first version): lines go nowhere.
    let mut skipping = true;
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim();
        if let Some(head) = line.strip_prefix("## ") {
            let head = head.trim();
            let (version, date) = match head.split_once(" - ") {
                Some((v, d)) => (v, Some(d.trim().to_owned())),
                None => (head, None),
            };
            let version = version.trim().trim_start_matches('[').trim_end_matches(']').trim_start_matches('v');
            skipping = version.eq_ignore_ascii_case("unreleased");
            if !skipping {
                out.push(Entry { version: version.to_owned(), date, sections: Vec::new() });
            }
            continue;
        }
        if skipping {
            continue;
        }
        let Some(entry) = out.last_mut() else { continue };
        if let Some(kind) = line.strip_prefix("### ") {
            entry.sections.push(Section { kind: kind.trim().to_owned(), items: Vec::new() });
            continue;
        }
        // Link definitions (`[2.9.2]: https://...`) and blank lines.
        if trimmed.is_empty() || (trimmed.starts_with('[') && trimmed.contains("]: ")) {
            continue;
        }
        if entry.sections.is_empty() {
            entry.sections.push(Section::default());
        }
        let section = entry.sections.last_mut().unwrap();
        let bullet = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* "));
        match (bullet, section.items.last_mut()) {
            (Some(text), _) => section.items.push(text.trim().to_owned()),
            // A bullet's next lines (indented).
            (None, Some(last)) if line.starts_with(char::is_whitespace) => {
                last.push(' ');
                last.push_str(trimmed);
            }
            (None, _) => section.items.push(trimmed.to_owned()),
        }
    }
    for e in &mut out {
        e.sections.retain(|s| !s.items.is_empty());
    }
    out
}

/// A release's notes: its changelog section, without the version's heading
/// (or with it).
pub fn parse_notes(body: &str, version: &str, date: Option<&str>) -> Entry {
    let head = match date {
        Some(d) => format!("## [{version}] - {d}\n"),
        None => format!("## [{version}]\n"),
    };
    let mut entries = parse(&(head + body));
    let mut entry = entries.remove(0);
    // Notes that had their own heading: its sections.
    if entry.sections.is_empty()
        && let Some(own) = entries.into_iter().find(|e| !e.sections.is_empty())
    {
        entry.sections = own.sections;
    }
    entry
}

/// The entries newer than `after` up to `upto` (both versions), from the
/// changelog.
pub fn between<'a>(entries: &'a [Entry], after: &semver::Version, upto: &semver::Version) -> Vec<&'a Entry> {
    entries.iter().filter(|e| semver::Version::parse(&e.version).is_ok_and(|v| &v > after && &v <= upto)).collect()
}

/// A section's colour.
fn colour(kind: &str) -> Color32 {
    match kind.to_ascii_lowercase().as_str() {
        "added" => Color32::from_rgb(0x6C, 0xC6, 0x7A),
        "changed" => Color32::from_rgb(0x6A, 0xA8, 0xF0),
        "fixed" => theme::ACCENT,
        "removed" | "deprecated" => Color32::from_rgb(0xE8, 0x6B, 0x6B),
        "security" => Color32::from_rgb(0xC0, 0x8C, 0xF0),
        _ => theme::WEAK,
    }
}

/// A line's markdown (`**bold**`, `` `code` ``, `*italic*`, `[text](url)`)
/// as formatted text.
pub fn inline(text: &str, size: f32, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let plain = egui::TextFormat { font_id: FontId::proportional(size), color: theme::TEXT, ..Default::default() };
    let bold = egui::TextFormat { font_id: theme::strong(size), color: Color32::WHITE, ..Default::default() };
    let code = egui::TextFormat {
        font_id: FontId::monospace(size - 1.0),
        color: Color32::from_rgb(0xF2, 0xC2, 0x9A),
        background: theme::FIELD,
        ..Default::default()
    };
    let link = egui::TextFormat {
        color: theme::ACCENT,
        underline: egui::Stroke::new(1.0, theme::ACCENT.gamma_multiply(0.6)),
        ..plain.clone()
    };
    let italic = egui::TextFormat { italics: true, ..plain.clone() };
    let mut rest = text;
    let mut run = String::new();
    let flush = |job: &mut LayoutJob, run: &mut String| {
        if !run.is_empty() {
            job.append(run, 0.0, plain.clone());
            run.clear();
        }
    };
    while let Some(c) = rest.chars().next() {
        let spans: [(&str, &str, &egui::TextFormat); 3] = [("**", "**", &bold), ("`", "`", &code), ("*", "*", &italic)];
        let found = spans.iter().find_map(|(open, close, format)| {
            let inner = rest.strip_prefix(open)?;
            // Markdown's rule: no space just inside the markers (`2 * 3`).
            let end = inner.find(close).filter(|&e| {
                e > 0 && !inner[..e].starts_with(char::is_whitespace) && !inner[..e].ends_with(char::is_whitespace)
            })?;
            Some((&inner[..end], open.len() + end + close.len(), *format))
        });
        if let Some((inner, len, format)) = found {
            flush(&mut job, &mut run);
            job.append(inner, 0.0, format.clone());
            rest = &rest[len..];
            continue;
        }
        // [text](url): the text, as a link reads.
        if c == '['
            && let Some(close) = rest.find("](")
            && let Some(end) = rest[close..].find(')')
        {
            flush(&mut job, &mut run);
            job.append(&rest[1..close], 0.0, link.clone());
            rest = &rest[close + end + 1..];
            continue;
        }
        run.push(c);
        rest = &rest[c.len_utf8()..];
    }
    flush(&mut job, &mut run);
    job
}

/// Draws entries one under the other; `installed` marks the version
/// running.
pub fn show(ui: &mut egui::Ui, entries: &[&Entry], installed: Option<&str>) {
    for (n, e) in entries.iter().enumerate() {
        if n > 0 {
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(&e.version).font(theme::heading(theme::SIZE + 4.0)).color(Color32::WHITE));
            if let Some(d) = &e.date {
                ui.label(RichText::new(d).color(theme::WEAK));
            }
            if installed == Some(e.version.as_str()) {
                pill(ui, "installed", theme::WEAK);
            }
        });
        for s in &e.sections {
            ui.add_space(6.0);
            let c = colour(&s.kind);
            if !s.kind.is_empty() {
                pill(ui, &s.kind, c);
                ui.add_space(2.0);
            }
            for item in &s.items {
                ui.horizontal_top(|ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new("•").color(c).strong());
                    let wrap = ui.available_width();
                    ui.add(egui::Label::new(inline(item, theme::SIZE, wrap)).wrap());
                });
            }
        }
    }
}

/// A small coloured label.
pub fn pill(ui: &mut egui::Ui, text: &str, c: Color32) {
    egui::Frame::new()
        .fill(c.gamma_multiply(0.16))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(7, 1))
        .show(ui, |ui| ui.label(RichText::new(text).font(theme::strong(theme::SIZE - 2.0)).color(c)));
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "# Changelog\n\nIntro [Keep a Changelog](https://x).\n\n## [Unreleased]\n\n### Added\n- not yet\n\n\
        ## [2.10.0] - 2026-12-03\n\n### Added\n- **Freehand** buildings: drawn\n  as the pen draws.\n- Another.\n\n\
        ### Fixed\n- A `field` fix.\n\n## [2.9.2] - 2026-11-30\n\n### Changed\n- Things.\n\n\
        [2.10.0]: https://github.com/x/compare/v2.9.2...v2.10.0\n";

    #[test]
    fn versions_and_their_lists() {
        let e = parse(LOG);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].version.as_str(), e[0].date.as_deref()), ("2.10.0", Some("2026-12-03")));
        assert_eq!(e[0].sections.len(), 2);
        assert_eq!(e[0].sections[0].items, ["**Freehand** buildings: drawn as the pen draws.", "Another."]);
        assert_eq!(e[0].sections[1].kind, "Fixed");
        assert_eq!(e[1].sections[0].items, ["Things."]);
        let v = |s| semver::Version::parse(s).unwrap();
        assert_eq!(between(&e, &v("2.9.2"), &v("2.10.0")).len(), 1);
        assert_eq!(between(&e, &v("2.9.1"), &v("2.10.0")).len(), 2);
    }

    #[test]
    fn notes_as_releases_have_them() {
        let body = "### Added\r\n- **Place in** is on the\r\n  toolbar.\r\n\r\n### Fixed\r\n- Wrapping.\r\n";
        let e = parse_notes(body, "2.9.2", Some("2026-11-30"));
        assert_eq!(e.sections.len(), 2);
        assert_eq!(e.sections[0].items, ["**Place in** is on the toolbar."]);
        let own = parse_notes("## [2.9.2] - 2026-11-30\n### Fixed\n- x\n", "2.9.2", None);
        assert_eq!(own.sections[0].kind, "Fixed");
        let plain = parse_notes("Just some words.", "2.0.0", None);
        assert_eq!(plain.sections[0].items, ["Just some words."]);
        // Every version in the real changelog has something under it.
        let real = parse(include_str!("../../../../CHANGELOG.md"));
        assert!(real.len() > 10 && real.iter().all(|e| !e.sections.is_empty()), "{:?}", real.first());
    }

    #[test]
    fn inline_markdown() {
        let job = inline("A **bold** and `code`, [a link](https://x) *it*.", 14.0, 300.0);
        assert_eq!(job.text, "A bold and code, a link it.");
        assert_eq!(job.sections.len(), 9);
        // Unclosed markers stay as they are.
        assert_eq!(inline("2 * 3 and **x", 14.0, 300.0).text, "2 * 3 and **x");
    }
}
