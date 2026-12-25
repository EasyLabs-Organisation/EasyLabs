//! Path patterns: `**` stands for any number of folders, `*` for any text within one
//! name, `?` for one character. Paths use `/` between folders.

use regex::Regex;

/// A compiled path pattern.
#[derive(Clone, Debug)]
pub struct Glob {
    text: String,
    regex: Regex,
}

impl Glob {
    /// Compiles a pattern.
    pub fn new(pattern: &str) -> Glob {
        let mut source = String::from("^");
        let chars: Vec<char> = pattern.chars().collect();
        let mut index = 0;
        while index < chars.len() {
            let c = chars[index];
            match c {
                '*' if chars.get(index + 1) == Some(&'*') => {
                    // `**/` matches zero or more folders; a trailing `**` matches the rest.
                    if chars.get(index + 2) == Some(&'/') {
                        source.push_str("(?:[^/]*/)*");
                        index += 3;
                    } else {
                        source.push_str(".*");
                        index += 2;
                    }
                    continue;
                }
                '*' => source.push_str("[^/]*"),
                '?' => source.push_str("[^/]"),
                other => source.push_str(&regex::escape(&other.to_string())),
            }
            index += 1;
        }
        source.push('$');
        Glob {
            text: pattern.to_string(),
            // The source is built from escaped characters and fixed pieces only.
            regex: Regex::new(&source).expect("a glob always compiles"),
        }
    }

    /// Whether the path matches the pattern.
    pub fn matches(&self, path: &str) -> bool {
        self.regex.is_match(path)
    }

    /// The pattern as written.
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

/// Whether the path matches any of the patterns.
pub fn matches_any(patterns: &[&str], path: &str) -> bool {
    patterns
        .iter()
        .any(|pattern| Glob::new(pattern).matches(path))
}

#[cfg(test)]
mod tests {
    use super::Glob;

    #[test]
    fn stars_and_double_stars() {
        assert!(Glob::new("crates/*/locales/de.toml").matches("crates/a/locales/de.toml"));
        assert!(!Glob::new("crates/*/locales/de.toml").matches("crates/a/b/locales/de.toml"));
        assert!(Glob::new("**/*.ttf").matches("a.ttf"));
        assert!(Glob::new("**/*.ttf").matches("assets/fonts/x/a.ttf"));
        assert!(Glob::new("tools/**").matches("tools/a/b.rs"));
        assert!(!Glob::new("tools/*.rs").matches("tools/a/b.rs"));
    }
}
