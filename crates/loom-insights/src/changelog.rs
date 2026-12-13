//! The changelog shipped inside the program and the rule for announcing it once per update.

use std::cmp::Ordering;

/// `CHANGELOG.md` of the repository, Keep a Changelog style.
pub const EMBEDDED: &str = include_str!("../../../CHANGELOG.md");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// `Added`, `Changed`, `Fixed`...
    pub title: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// `0.1.0`, or `Unreleased`.
    pub version: String,
    /// The text after the dash of the heading, such as a date or `Unreleased`.
    pub date: Option<String>,
    pub groups: Vec<Group>,
}

/// Releases in file order (newest first).
pub fn parse(text: &str) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            let heading = heading.trim();
            let (version, rest) = match heading.strip_prefix('[').and_then(|h| h.split_once(']')) {
                Some((version, rest)) => (version, rest),
                None => heading.split_once(' ').unwrap_or((heading, "")),
            };
            let date = rest.trim().trim_start_matches('-').trim();
            releases.push(Release {
                version: version.trim().to_owned(),
                date: (!date.is_empty()).then(|| date.to_owned()),
                groups: Vec::new(),
            });
        } else if let Some(title) = trimmed.strip_prefix("### ") {
            if let Some(release) = releases.last_mut() {
                release.groups.push(Group {
                    title: title.trim().to_owned(),
                    items: Vec::new(),
                });
            }
        } else if let Some(item) = trimmed.trim_start().strip_prefix("- ") {
            if let Some(group) = releases.last_mut().and_then(|r| r.groups.last_mut()) {
                group.items.push(item.trim().to_owned());
            }
        } else if line.starts_with(' ')
            && !trimmed.trim().is_empty()
            && let Some(item) = releases
                .last_mut()
                .and_then(|r| r.groups.last_mut())
                .and_then(|g| g.items.last_mut())
        {
            item.push(' ');
            item.push_str(trimmed.trim());
        }
    }
    releases
}

/// The embedded changelog with `Unreleased` shown as `current` when `current` has no section.
pub fn builtin(current: &str) -> Vec<Release> {
    resolve(parse(EMBEDDED), current)
}

/// Gives a leading `Unreleased` section the number of the running version, unless that
/// version already has its own section.
pub fn resolve(mut releases: Vec<Release>, current: &str) -> Vec<Release> {
    let has_current = releases.iter().any(|r| r.version == current);
    if let Some(first) = releases.first_mut()
        && first.version.eq_ignore_ascii_case("unreleased")
    {
        if has_current {
            releases.remove(0);
        } else {
            current.clone_into(&mut first.version);
            first.date.get_or_insert_with(|| "Unreleased".to_owned());
        }
    }
    releases
}

fn numbers(version: &str) -> Vec<u64> {
    version
        .split(['-', '+'])
        .next()
        .unwrap_or_default()
        .split('.')
        .map(|part| part.trim().parse().unwrap_or(0))
        .collect()
}

/// Compares dotted version numbers; a pre-release suffix is ignored.
pub fn compare_versions(a: &str, b: &str) -> Ordering {
    let (a, b) = (numbers(a), numbers(b));
    (0..a.len().max(b.len()))
        .map(|i| a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0)))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// Which version the user last saw, from the state file and whether the first-run tour is done:
/// `None` when this is a fresh install (the tour comes first, nothing to announce).
pub fn last_seen(stored: Option<&str>, tour_done: bool) -> Option<String> {
    match stored {
        Some(version) if !version.trim().is_empty() => Some(version.trim().to_owned()),
        _ => tour_done.then(|| "0.0.0".to_owned()),
    }
}

/// The releases newer than `seen` up to `current`, newest first. Empty when there is nothing
/// to announce (same version, a downgrade, or a fresh install).
pub fn since<'a>(releases: &'a [Release], seen: Option<&str>, current: &str) -> Vec<&'a Release> {
    let Some(seen) = seen else { return Vec::new() };
    releases
        .iter()
        .filter(|r| {
            compare_versions(&r.version, seen).is_gt()
                && compare_versions(&r.version, current).is_le()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Changelog\n\nIntro text.\n\n## [Unreleased]\n\n### Added\n\n- Insights page with\n  charts and a report.\n- Quit animation.\n\n### Fixed\n\n- A crash.\n\n## [0.0.2] - 2026-01-02\n\n### Added\n\n- Dim.\n\n## [0.0.1] - 2026-01-01\n\n### Added\n\n- First.\n";

    #[test]
    fn parse_reads_releases_groups_and_wrapped_items() {
        let releases = parse(SAMPLE);
        let versions: Vec<_> = releases.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["Unreleased", "0.0.2", "0.0.1"]);
        assert_eq!(releases[1].date.as_deref(), Some("2026-01-02"));
        assert_eq!(releases[0].date, None);
        let titles: Vec<_> = releases[0]
            .groups
            .iter()
            .map(|g| g.title.as_str())
            .collect();
        assert_eq!(titles, ["Added", "Fixed"]);
        assert_eq!(
            releases[0].groups[0].items,
            ["Insights page with charts and a report.", "Quit animation."]
        );
    }

    #[test]
    fn unreleased_takes_the_running_version_unless_it_has_its_own_section() {
        let shown = resolve(parse(SAMPLE), "0.1.0");
        assert_eq!(
            (shown[0].version.as_str(), shown[0].date.as_deref()),
            ("0.1.0", Some("Unreleased"))
        );
        let released = resolve(parse(SAMPLE), "0.0.2");
        assert_eq!(released.len(), 2);
        assert_eq!(released[0].version, "0.0.2");
    }

    #[test]
    fn versions_compare_numerically_and_ignore_prerelease_suffixes() {
        assert!(compare_versions("0.10.0", "0.9.9").is_gt());
        assert!(compare_versions("1.0", "1.0.0").is_eq());
        assert!(compare_versions("0.1.0-alpha.1", "0.1.0").is_eq());
        assert!(compare_versions("0.0.1", "0.1.0").is_lt());
    }

    #[test]
    fn announcements_cover_updates_only_never_fresh_installs_or_repeats() {
        let releases = resolve(parse(SAMPLE), "0.1.0");
        let new = |seen: Option<&str>| -> Vec<&str> {
            since(&releases, seen, "0.1.0")
                .iter()
                .map(|r| r.version.as_str())
                .collect()
        };
        assert_eq!(new(Some("0.0.1")), ["0.1.0", "0.0.2"]);
        assert_eq!(new(Some("0.0.2")), ["0.1.0"]);
        assert!(new(Some("0.1.0")).is_empty());
        assert!(new(Some("0.2.0")).is_empty());
        assert!(new(None).is_empty());
        assert_eq!(since(&releases, Some("0.0.0"), "0.0.2").len(), 2);
    }

    #[test]
    fn last_seen_falls_back_to_the_oldest_version_only_after_the_first_run_tour() {
        assert_eq!(last_seen(Some(" 0.0.2 "), false).as_deref(), Some("0.0.2"));
        assert_eq!(last_seen(None, true).as_deref(), Some("0.0.0"));
        assert_eq!(last_seen(Some(""), true).as_deref(), Some("0.0.0"));
        assert_eq!(last_seen(None, false), None);
    }

    #[test]
    fn the_embedded_changelog_has_a_section_for_the_running_version() {
        let releases = builtin(env!("CARGO_PKG_VERSION"));
        assert_eq!(releases[0].version, env!("CARGO_PKG_VERSION"));
        assert!(releases[0].groups.iter().any(|g| !g.items.is_empty()));
        assert!(
            releases[0]
                .groups
                .iter()
                .flat_map(|g| &g.items)
                .all(|i| !i.is_empty())
        );
    }
}
