//! Static Lua string arguments for Move to Folder. Never run source to check a path.
use super::same_path;
use crate::scene_editor::component_workspace::editor_scripts::buttons;
use std::borrow::Cow;

/// Inspector and gizmo declarations resolve a suffix. Asset reads and writes
/// use exact paths relative to Assets. Runtime require uses exact module names.
pub(super) fn names(
    text: &str,
    source: &str,
    destination: &str,
    editor: bool,
) -> Result<bool, String> {
    let relative = source.strip_prefix("Assets/").unwrap_or(source);
    let module = relative.strip_suffix(".lua");
    let mut previous = [""; 5];
    for token in rot_behavior::lua_source_tokens(text) {
        // Only a table field has the Inspector's suffix semantics. A local
        // variable named script can still hold an exact read_asset path.
        let field = editor
            && (matches!(&previous[2..], ["{" | "," | ";", "script", "="])
                || matches!(previous, ["{" | "," | ";", "[", "script key", "]", "="]));
        if field && token == "(" {
            continue;
        }
        let mut syntax = token;
        if let Some(literal) = string(token)? {
            let value = literal.as_ref();
            if value == "script" {
                syntax = "script key";
            }
            if field {
                let binding = value.trim();
                if buttons::names(binding, source) != buttons::names(binding, destination) {
                    return Ok(true);
                }
            } else if same_path(value, source)
                || (editor && same_path(value, relative))
                || module == Some(value)
            {
                return Ok(true);
            }
        }
        previous.rotate_left(1);
        previous[4] = syntax;
    }
    Ok(false)
}

fn invalid() -> String {
    "An unfinished or invalid Lua string prevents checking paths.".into()
}

fn string(token: &str) -> Result<Option<Cow<'_, str>>, String> {
    if let Some(open) = token.strip_prefix('[') {
        if token.len() == 1 {
            return Ok(None);
        }
        let level = open.bytes().take_while(|b| *b == b'=').count();
        let body = open[level..]
            .strip_prefix('[')
            .and_then(|body| body.strip_suffix(&format!("]{}]", "=".repeat(level))))
            .ok_or_else(invalid)?;
        let body = body
            .strip_prefix("\r\n")
            .or_else(|| body.strip_prefix("\n\r"))
            .or_else(|| body.strip_prefix(['\r', '\n']))
            .unwrap_or(body);
        return Ok(Some(Cow::Borrowed(body)));
    }
    if !token.starts_with(['"', '\'']) {
        return Ok(None);
    }
    let body = token[1..].strip_suffix(&token[..1]).ok_or_else(invalid)?;
    if !body.contains('\\') {
        return Ok(Some(Cow::Borrowed(body)));
    }
    // Decode as bytes. Lua also permits binary strings that cannot name
    // a Unicode project path.
    let mut bytes = body.bytes().peekable();
    let mut out = Vec::with_capacity(body.len());
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        match bytes.next().ok_or_else(invalid)? {
            b'z' => while bytes.next_if(u8::is_ascii_whitespace).is_some() {},
            b'x' => {
                let mut value = 0;
                for _ in 0..2 {
                    let digit = bytes
                        .next()
                        .and_then(|b| char::from(b).to_digit(16))
                        .ok_or_else(invalid)?;
                    value = value * 16 + digit;
                }
                out.push(value as u8);
            }
            b'u' if bytes.next() == Some(b'{') => {
                let mut value = 0_u32;
                let mut count = 0;
                loop {
                    let digit = bytes.next().ok_or_else(invalid)?;
                    if digit == b'}' && count > 0 {
                        break;
                    }
                    let n = char::from(digit).to_digit(16).ok_or_else(invalid)?;
                    value = value
                        .checked_mul(16)
                        .and_then(|a| a.checked_add(n))
                        .ok_or_else(invalid)?;
                    count += 1;
                }
                let Some(ch) = char::from_u32(value) else {
                    return Ok(None);
                };
                out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            }
            b @ b'0'..=b'9' => {
                let mut value = u16::from(b - b'0');
                for _ in 0..2 {
                    let Some(digit) = bytes.next_if(u8::is_ascii_digit) else {
                        break;
                    };
                    value = value * 10 + u16::from(digit - b'0');
                }
                out.push(u8::try_from(value).map_err(|_| invalid())?);
            }
            b @ (b'\\' | b'"' | b'\'') => out.push(b),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(11),
            b'\n' | b'\r' => out.push(b'\n'),
            _ => return Err(invalid()),
        }
    }
    Ok(String::from_utf8(out).ok().map(Cow::Owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_references_lua_decodes_literals_ignores_comments_and_respects_suffixes() {
        assert!(names(
            "local script = 'helper.lua'; editor.read_asset(script)",
            "Assets/helper.lua",
            "Assets/Archive/helper.lua",
            true
        )
        .unwrap());
        for line in [
            r#"return { inspector={ ['script'] = ('Scripts/helper.lua') } }"#,
            r#"return { gizmo = { script = '  Scripts/helper.lua\t' } }"#,
            r#"return { gizmo = { ["scr\105pt"] = 'Scripts/helper.lua' } }"#,
        ] {
            assert!(
                names(
                    line,
                    "Assets/More/Scripts/helper.lua",
                    "Assets/Archive/helper.lua",
                    true
                )
                .unwrap(),
                "{line}"
            );
            assert!(
                !names(
                    line,
                    "Assets/More/Scripts/helper.lua",
                    "Assets/More/Far/Scripts/helper.lua",
                    true
                )
                .unwrap(),
                "{line}"
            );
        }
        let file = "Assets/Scripts/helper.lua";
        let to = "Assets/Archive/helper.lua";
        for line in [
            r#"editor.read_asset("Scripts\047helper.lua")"#,
            r#"editor.read_asset('Scripts\u{2F}hel\x70er.lua')"#,
            "editor.write_asset([=[\nScripts/helper.lua]=], 'test')",
            "return { script = 'Scripts/helper.lua' }",
            "return require 'Scripts/helper'",
            "return require([[Scripts/helper]])",
            "-- comment\rreturn require('Scripts/helper')",
            "editor.read_asset('Scripts/\\z \n helper.lua')",
        ] {
            assert!(names(line, file, to, true).unwrap(), "{line}");
        }
        for line in [
            "-- Assets/Scripts/helper.lua\nreturn {script = 'helper.lua'}",
            "--[=[\n require('Scripts/helper')\n]=]\nreturn {}",
            "print('Assets/Scripts/helper.lua.bak')",
            "return require('scripts/helper')",
            "return {script = 'helper.lua'}",
            "print('\\255')",
        ] {
            assert!(!names(line, file, to, true).unwrap(), "{line}");
        }
        assert!(names("editor.read_asset('Scripts/helper.lua", file, to, true).is_err());
    }
}
