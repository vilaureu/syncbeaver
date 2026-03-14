//! Filter rules for excluding paths from watching

use std::{
    fmt::{self, Display},
    path::Path,
};

use anyhow::{Context, Result, bail};
use regex::Regex;

/// A chain of filter rules
pub struct FilterChain {
    filters: Vec<Filter>,
}

impl FilterChain {
    pub fn new<'i, I, S>(rules: I) -> Result<Self>
    where
        I: IntoIterator<Item = &'i S> + 'i,
        S: AsRef<str> + ?Sized + 'i,
    {
        let mut filters = Vec::new();
        for rule in rules {
            filters.push(
                Filter::new(rule.as_ref()).with_context(|| {
                    format!("failed to compile filter rule “{}”", rule.as_ref())
                })?,
            );
        }
        Ok(Self { filters })
    }

    /// Check if the given path is excluded by the filter rules
    ///
    /// The rules are applied in order and the first matching rule determines whether a path is
    /// included or excluded.
    /// If no rule matches, the path is included.
    pub fn excludes(&self, path: &Path) -> bool {
        let Some(path) = path.to_str() else {
            log::warn!("cannot apply filter to non-unicode path path={:?}", path);
            return false;
        };

        for filter in &self.filters {
            if filter.rule.is_match(path) {
                let excluded = !filter.include;
                log::trace!(
                    r#"filter decision path={:?} rule="{}" decision={}"#,
                    path,
                    filter,
                    if excluded { "excluded" } else { "included" }
                );
                return excluded;
            }
        }
        log::trace!(
            "filter decision path={:?} matched_rule=none decision=included",
            path
        );
        false
    }
}

#[derive(Debug)]
struct Filter {
    include: bool,
    rule: Regex,
}

impl Filter {
    fn new(rule: &str) -> Result<Self> {
        let include = match rule.get(0..2) {
            Some("+ ") => true,
            Some("- ") => false,
            _ => bail!("filter rule must start with '+ ' or '- '"),
        };
        let rule = compile_filter_rule(&rule[2..])?;
        Ok(Self { include, rule })
    }
}

impl Display for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.include {
            write!(f, "+ {}", self.rule.as_str())
        } else {
            write!(f, "- {}", self.rule.as_str())
        }
    }
}

/// Compile a filter rule into a regular expression
///
/// The filter rule syntax is a subset of _rsync_’s filter rules.
fn compile_filter_rule(mut rule: &str) -> Result<Regex> {
    let mut re = String::new();
    if rule.starts_with('/') {
        re.push('^');
        rule = &rule[1..];
    }

    while !rule.is_empty() {
        if rule == "/***" {
            re.push_str("(?:/.*)?");
            break;
        } else if rule.starts_with("**") {
            re.push_str(".*");
            rule = &rule[2..];
        } else if rule.starts_with('*') {
            re.push_str("[^/]*");
            rule = &rule[1..];
        } else if rule.starts_with('?') {
            re.push_str("[^/]");
            rule = &rule[1..];
        } else if rule == "/" {
            break;
        } else {
            let c = &rule[0..1];
            re.push_str(&regex::escape(c));
            rule = &rule[1..];
        }
    }
    re.push('$');

    Regex::new(&re).context("regular expression compilation failed")
}

#[cfg(test)]
mod tests {
    #[test]
    fn compile() {
        let cases = vec![
            ("foo", "foo$"),
            ("/foo/bar", "^foo/bar$"),
            ("/foo/*/bar", "^foo/[^/]*/bar$"),
            ("/foo/**/bar", "^foo/.*/bar$"),
            ("/foo/***", "^foo(?:/.*)?$"),
            ("/foo/bar/", "^foo/bar$"),
            ("foo/bar", "foo/bar$"),
            ("/foo?bar", "^foo[^/]bar$"),
        ];
        for (input, expected_re) in cases {
            let re = super::compile_filter_rule(input).unwrap();
            assert_eq!(re.as_str(), expected_re, "input: {}", input);
        }
    }
}
