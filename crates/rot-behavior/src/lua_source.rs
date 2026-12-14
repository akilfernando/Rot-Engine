//! Read Lua tokens without executing project code.

fn long_string_len(text: &str) -> Option<usize> {
    let opening = text.strip_prefix('[')?;
    let equals = opening.bytes().take_while(|&byte| byte == b'=').count();
    let content = opening[equals..].strip_prefix('[')?;
    let closing = format!("]{}]", "=".repeat(equals));
    Some(
        content
            .find(&closing)
            .map_or(text.len(), |end| equals + 2 + end + closing.len()),
    )
}

/// Lua source tokens with whitespace and comments omitted. Returns slices
/// of the original text and never loads it into the Lua runtime.
pub fn lua_source_tokens(mut remaining: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || loop {
        remaining = remaining.trim_start();
        let first = remaining.chars().next()?;
        if let Some(comment) = remaining.strip_prefix("--") {
            let len = long_string_len(comment)
                .unwrap_or_else(|| comment.find(['\r', '\n']).unwrap_or(comment.len()));
            remaining = &comment[len..];
            continue;
        }
        let len = if first == '\'' || first == '"' {
            let mut escaped = false;
            let end = remaining[1..].char_indices().find(|&(_, ch)| {
                if escaped {
                    escaped = false;
                    false
                } else if ch == '\\' {
                    escaped = true;
                    false
                } else {
                    ch == first
                }
            });
            end.map_or(remaining.len(), |(index, _)| index + 2)
        } else if let Some(len) = long_string_len(remaining) {
            len
        } else if first == '_' || first.is_ascii_alphanumeric() {
            remaining
                .bytes()
                .take_while(|&byte| byte == b'_' || byte.is_ascii_alphanumeric())
                .count()
        } else {
            first.len_utf8()
        };
        let (token, rest) = remaining.split_at(len);
        remaining = rest;
        return Some(token);
    })
}
