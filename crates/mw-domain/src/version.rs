use std::sync::LazyLock;

/// Версия программы для человека, журнала, API и резервных копий. Для четвёртого числового
/// компонента в Cargo и npm используется SemVer-метка сборки: `1.2.3+4` означает `1.2.3.4`.
pub fn product_version() -> &'static str {
    static VERSION: LazyLock<String> = LazyLock::new(|| display_version(env!("CARGO_PKG_VERSION")));
    &VERSION
}

fn display_version(package: &str) -> String {
    if let Some((release, build)) = package.split_once('+')
        && !release.contains('-')
        && !build.is_empty()
        && build.bytes().all(|b| b.is_ascii_digit())
    {
        return format!("{release}.{build}");
    }
    package.to_owned()
}

#[cfg(test)]
mod tests {
    use super::display_version;

    #[test]
    fn only_a_numeric_build_of_a_stable_release_becomes_a_fourth_component() {
        for (package, display) in [
            ("1.2.3+4", "1.2.3.4"),
            ("2.0.5+17", "2.0.5.17"),
            ("1.2.3", "1.2.3"),
            ("1.2.3-rc.1", "1.2.3-rc.1"),
            ("1.2.3-rc.1+4", "1.2.3-rc.1+4"),
            ("1.2.3+build.4", "1.2.3+build.4"),
        ] {
            assert_eq!(display_version(package), display);
        }
    }
}
