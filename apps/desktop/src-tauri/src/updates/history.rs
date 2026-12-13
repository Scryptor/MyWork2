//! Встроенная история не зависит от сети и не включает предложения обновиться.
use super::{Release, github};
use semver::Version;
use std::collections::BTreeMap;

pub(super) fn releases(current: &str, notes: &str) -> Vec<Release> {
    let archive = include_str!(concat!(env!("OUT_DIR"), "/release-history.txt"))
        .split_terminator('\0')
        .filter_map(|record| record.split_once('\n'));
    select(current, notes, archive)
}

fn select<'a>(
    current: &str,
    notes: &'a str,
    archive: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<Release> {
    let Ok(current) = Version::parse(current) else {
        return Vec::new();
    };
    let mut entries = BTreeMap::new();
    for (name, text) in archive {
        let Ok(version) = Version::parse(name) else {
            continue;
        };
        if (version == current || (version < current && version.pre.is_empty()))
            && !text.trim().is_empty()
        {
            entries.insert(version, text);
        }
    }
    if !notes.trim().is_empty() {
        entries.insert(current, notes);
    }
    entries
        .into_iter()
        .rev()
        .take(10)
        .map(|(version, notes)| {
            let version = version.to_string();
            Release {
                url: github::page(&version),
                version,
                notes: notes.to_owned(),
                size: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_local_versions_and_prefers_the_notes_of_this_build() {
        let history = releases("0.1.2", "Новые заметки");
        let versions: Vec<_> = history.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, ["0.1.2", "0.1.1", "0.1.0"]);
        assert_eq!(history[0].notes, "Новые заметки");
        assert!(history[1].notes.contains("Приём и выдача"));
        assert_eq!(
            history[1].url,
            "https://github.com/Scryptor/MyWork2/releases/tag/v0.1.1"
        );
    }

    #[test]
    fn keeps_only_the_current_preview_and_older_stable_versions_in_semver_order() {
        let archive = [
            ("1.0.2", "Два"),
            ("1.0.10-rc.2", "Предрелиз"),
            ("1.0.10-rc.1", "Прошлый предрелиз"),
            ("1.0.10", "Будущий выпуск"),
            ("1.0.9", " \n"),
            ("1.0.8", "Восемь"),
            ("README", "Список"),
        ];
        let history = select("1.0.10-rc.2", "  ", archive);
        let notes: Vec<_> = history.iter().map(|r| r.notes.as_str()).collect();
        assert_eq!(notes, ["Предрелиз", "Восемь", "Два"]);
    }

    #[test]
    fn current_notes_without_a_file_count_towards_the_limit() {
        let archive = [
            ("1.0.0", "0"),
            ("1.0.1", "1"),
            ("1.0.2", "2"),
            ("1.0.3", "3"),
            ("1.0.4", "4"),
            ("1.0.5", "5"),
            ("1.0.6", "6"),
            ("1.0.7", "7"),
            ("1.0.8", "8"),
            ("1.0.9", "9"),
        ];
        let history = select("1.0.10", "10", archive);
        assert_eq!(history.len(), 10);
        assert_eq!(history[0].notes, "10");
        assert_eq!(history[9].notes, "1");
    }
}
