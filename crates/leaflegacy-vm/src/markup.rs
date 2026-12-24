use std::collections::{BTreeMap, BTreeSet};

/// Flattened display text derived from the normalized pack markup contract.
///
/// This is intentionally a static first-message layout representation, not a
/// complete engine text-state machine. Timed waits, key waits, display tags,
/// and layout controls are counted and omitted. Ruby emits its base text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlattenedText {
    pub text: String,
    pub control_counts: BTreeMap<String, u64>,
    pub unsupported_tokens: Vec<String>,
}

fn count_control(counts: &mut BTreeMap<String, u64>, name: &str) {
    *counts.entry(name.to_string()).or_insert(0) += 1;
}

fn count_token_control(counts: &mut BTreeMap<String, u64>, token: &str) {
    let name = token
        .split(':')
        .next()
        .unwrap_or(token)
        .trim_start_matches('/');
    count_control(counts, &format!("{{{name}}}"));
}

fn glyph_replacement(name: &str) -> Option<&'static str> {
    match name {
        "longdash" => Some("—"),
        "note" => Some("♪"),
        "heart" => Some("♥"),
        "wavedash" => Some("〜"),
        "sweat" => Some("💦"),
        _ => None,
    }
}

/// Lower normalized leaf-legacy markup into printable text for the software
/// first-message renderer.
///
/// Unknown brace sequences are preserved literally and reported. That is a
/// deliberate fail-visible behavior: malformed translator markup should be
/// visible in QA output rather than silently deleting user text.
pub fn flatten_normalized_markup(input: &str) -> FlattenedText {
    let mut output = String::new();
    let mut control_counts = BTreeMap::new();
    let mut unsupported = BTreeSet::new();
    let mut rest = input;

    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        let after_open = &rest[start + 1..];
        let Some(end) = after_open.find('}') else {
            output.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let token = &after_open[..end];
        let mut handled = true;
        match token {
            "br" => {
                output.push('\n');
                count_control(&mut control_counts, "{br}");
            }
            "page" => {
                output.push('\n');
                count_control(&mut control_counts, "{page}");
            }
            "keywait" | "/tag" => {
                count_token_control(&mut control_counts, token);
            }
            _ if token.starts_with("wait:")
                || token.starts_with("tag:")
                || token.starts_with("size:")
                || token.starts_with("speed:")
                || token.starts_with("xoffset:")
                || token.starts_with("ctrl:") =>
            {
                count_token_control(&mut control_counts, token);
            }
            _ if token.starts_with("ruby:") => {
                count_control(&mut control_counts, "{ruby}");
                let body = &token[5..];
                if let Some(split) = body.find('|') {
                    output.push_str(&body[..split]);
                } else {
                    unsupported.insert(format!("{{{token}}}"));
                    output.push_str(body);
                }
            }
            _ if token.starts_with("glyph:") => {
                count_control(&mut control_counts, "{glyph}");
                let name = &token[6..];
                if let Some(replacement) = glyph_replacement(name) {
                    output.push_str(replacement);
                } else {
                    unsupported.insert(format!("{{{token}}}"));
                }
            }
            _ if token.starts_with("var:")
                || token.starts_with("name:")
                || token.starts_with("namepart:") =>
            {
                count_control(&mut control_counts, "{substitution}");
                unsupported.insert(format!("{{{token}}}"));
            }
            _ => {
                handled = false;
            }
        }
        if !handled {
            unsupported.insert(format!("{{{token}}}"));
            output.push('{');
            output.push_str(token);
            output.push('}');
        }
        rest = &after_open[end + 1..];
    }
    output.push_str(rest);

    FlattenedText {
        text: output,
        control_counts,
        unsupported_tokens: unsupported.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_line_controls_and_ruby() {
        let flat = flatten_normalized_markup(
            "Overlay integration probe.{br}{keywait}{ruby:漢字|かんじ}{wait:30}",
        );
        assert_eq!(flat.text, "Overlay integration probe.\n漢字");
        assert_eq!(flat.control_counts.get("{br}"), Some(&1));
        assert_eq!(flat.control_counts.get("{keywait}"), Some(&1));
        assert_eq!(flat.control_counts.get("{ruby}"), Some(&1));
        assert_eq!(flat.control_counts.get("{wait}"), Some(&1));
        assert!(flat.unsupported_tokens.is_empty());
    }

    #[test]
    fn unknown_markup_is_fail_visible() {
        let flat = flatten_normalized_markup("before{not-a-token}after");
        assert_eq!(flat.text, "before{not-a-token}after");
        assert_eq!(flat.unsupported_tokens, vec!["{not-a-token}"]);
    }

    #[test]
    fn dynamic_substitutions_are_reported_not_invented() {
        let flat = flatten_normalized_markup("{var:f2}hello");
        assert_eq!(flat.text, "hello");
        assert_eq!(flat.unsupported_tokens, vec!["{var:f2}"]);
        assert_eq!(flat.control_counts.get("{substitution}"), Some(&1));
    }
}
