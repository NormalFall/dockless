//! Request matching rules used as a fallback when no static file or API route
//! matches an incoming request.

/// The action taken when a [`Rule`] matches a request path.
#[derive(Debug, Clone, Copy)]
pub enum RuleType {
    /// Delegate handling to a fallback action.
    Fallback(FallbackType),
    // todo: add more rule types
}

/// The fallback behavior used by [`RuleType::Fallback`].
#[derive(Debug, Clone, Copy)]
pub enum FallbackType {
    /// Redirect the request to the given URL.
    Redirect(&'static str),
    /// Serve the static file at the given path.
    Serve(&'static str),
}

/// Maps a wildcard pattern to an action applied to matching request paths.
#[derive(Debug, Clone)]
pub struct Rule {
    /// Wildcard pattern matched against the request path.
    pattern: &'static str,
    /// Action to perform when the pattern matches.
    rule_ty: RuleType,
}

impl Rule {
    /// Creates a rule that applies `rule_ty` to paths matching `pattern`.
    pub const fn new(pattern: &'static str, rule_ty: RuleType) -> Self {
        Self { pattern, rule_ty }
    }
}

/// Returns the action of the first rule matching `source`, if any.
pub(crate) fn get_match_rule(source: &str, rules: &'static [Rule]) -> Option<RuleType> {
    for rule in rules {
        let pattern = heapless_wildcard::Pattern::new(rule.pattern);
        if pattern.is_match(source) {
            return Some(rule.rule_ty);
        }
    }

    None
}
