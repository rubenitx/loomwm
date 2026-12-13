//! Keeps loomwm running when the config file is broken: use the last config
//! that loaded, or the defaults, and tell the user why.

use std::path::{Path, PathBuf};

use loom_config::Config;

/// The config to run with and, when the file could not be used, a message for the user.
#[derive(Debug)]
pub struct Resolved {
    pub config: Config,
    pub notice: Option<String>,
}

/// Where the last config that loaded successfully is kept.
pub fn last_good_path(path: &Path) -> PathBuf {
    path.with_extension("last-good.toml")
}

pub fn resolve(
    path: &Path,
    current: Result<Config, String>,
    last_good: impl FnOnce() -> Option<Config>,
) -> Resolved {
    let error = match current {
        Ok(config) => {
            return Resolved {
                config,
                notice: None,
            };
        }
        Err(error) => error,
    };
    let (config, fallback) = match last_good() {
        Some(config) => (config, "the last configuration that worked"),
        None => (Config::default(), "the default configuration"),
    };
    Resolved {
        config,
        notice: Some(format!(
            "{} could not be loaded, so loomwm started with {fallback}.\n\n{error}\n\n\
             Fix the file and press Alt+Shift+R to reload it.",
            path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = "C:/Users/me/AppData/Roaming/loomwm/config.toml";

    fn custom() -> Config {
        "[layout]\ngap = 3".parse().unwrap()
    }

    #[test]
    fn a_valid_file_is_used_without_notice() {
        let resolved = resolve(Path::new(PATH), Ok(custom()), || panic!("not needed"));
        assert_eq!(resolved.config.layout.gap, 3);
        assert!(resolved.notice.is_none());
    }

    #[test]
    fn a_broken_file_falls_back_to_the_last_good_config_and_says_why() {
        let resolved = resolve(
            Path::new(PATH),
            Err("bad escape at line 195".into()),
            || Some(custom()),
        );
        assert_eq!(resolved.config.layout.gap, 3);
        let notice = resolved.notice.unwrap();
        assert!(notice.contains("bad escape at line 195"));
        assert!(notice.contains("the last configuration that worked"));
        assert!(notice.contains(PATH));
    }

    #[test]
    fn without_a_last_good_config_the_defaults_are_used() {
        let resolved = resolve(Path::new(PATH), Err("oops".into()), || None);
        assert_eq!(resolved.config, Config::default());
        assert!(
            resolved
                .notice
                .unwrap()
                .contains("the default configuration")
        );
    }

    #[test]
    fn last_good_copy_sits_next_to_the_config() {
        assert_eq!(
            last_good_path(Path::new("C:/x/config.toml")),
            PathBuf::from("C:/x/config.last-good.toml")
        );
    }
}
