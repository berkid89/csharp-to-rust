const RUST_KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "try", "type",
    "typeof", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

pub(crate) fn unique_name(base: String, used: impl Fn(&str) -> bool) -> String {
    let mut name = base.clone();
    let mut suffix = 2;
    while used(&name) {
        name = format!("{base}_{suffix}");
        suffix += 1;
    }
    name
}

pub(crate) fn rust_name(name: &str, role: &str) -> Result<String, String> {
    if name.starts_with('@') || !is_plain_identifier(name) {
        return Err(format!("unsupported {role} name '{name}'"));
    }
    if name == "_" {
        return Ok("_value".to_string());
    }
    let snake = to_snake_case(name);
    if RUST_KEYWORDS.contains(&snake.as_str()) {
        return Err(format!(
            "{role} name '{name}' becomes the Rust keyword '{snake}'"
        ));
    }
    Ok(snake)
}

pub(crate) fn is_plain_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first == '_' || first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}

pub(crate) fn to_snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut snake = String::new();
    for (index, &ch) in chars.iter().enumerate() {
        if ch.is_uppercase() {
            let previous_is_lower = index > 0 && chars[index - 1].is_lowercase();
            let next_is_lower = chars.get(index + 1).is_some_and(char::is_ascii_lowercase);
            let previous_is_upper = index > 0 && chars[index - 1].is_uppercase();
            if index > 0 && (previous_is_lower || (previous_is_upper && next_is_lower)) {
                snake.push('_');
            }
            snake.extend(ch.to_lowercase());
        } else {
            snake.push(ch);
        }
    }
    snake
}

use super::{Feature, accept, row};

pub(crate) const ROWS: &[Feature] = &[row(
    "snake_case names",
    "Plain ASCII identifiers that map to non-keyword Rust names. PascalCase becomes snake_case; C# names stay case-sensitive and Rust name collisions are disambiguated. Escaped identifiers and non-ASCII names are refused.",
    &[],
    &[accept(
        "public class Box { public static int WeightedSum(int value) { return value; } }",
    )],
)];
