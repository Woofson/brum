//! The page's script must not define the same function twice (#212): the last one silently
//! wins, so buttons can end up running the wrong code (as the admin Reset password button did
//! during #207).

use std::collections::BTreeMap;

#[test]
fn app_js_defines_each_function_once() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/app.js")).unwrap();
    let mut seen: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, line) in src.lines().enumerate() {
        let rest = line.strip_prefix("async ").unwrap_or(line);
        let Some(rest) = rest.strip_prefix("function ") else { continue };
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').collect();
        if !name.is_empty() {
            seen.entry(name).or_default().push(i + 1);
        }
    }
    let twice: Vec<String> = seen
        .iter()
        .filter(|(_, lines)| lines.len() > 1)
        .map(|(name, lines)| format!("{name} (lines {lines:?})"))
        .collect();
    assert!(seen.len() > 1000, "the scan found too few functions; did app.js move?");
    assert!(twice.is_empty(), "defined more than once in frontend/app.js: {}", twice.join(", "));
}
