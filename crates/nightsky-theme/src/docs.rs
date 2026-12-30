//! What's written for people and assistants, made from the token list so it
//! can't fall behind it.

use crate::catalog::{Kind, TOKENS};
use crate::resolve::builtins;

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Color => "colour",
        Kind::Number => "number",
        Kind::Flag => "true or false",
        Kind::Font => "font",
        Kind::Material => "material",
        Kind::Form => "form",
        Kind::Switch => "switcher style",
        Kind::Start => "start style",
        Kind::Menu => "menu form",
        Kind::Pointer => "pointer design",
        Kind::Motion => "motion",
        Kind::Atmosphere => "atmosphere",
        Kind::Centre => "centre ornament",
        Kind::Digits => "name change",
        Kind::Palette => "colours",
        Kind::WallTransition => "wallpaper transition",
        Kind::WallPicker => "wallpaper picker",
        Kind::WidgetFrame => "widget frame",
        Kind::ClockStyle => "clock style",
        Kind::Layout => "widget layout",
    }
}

fn groups() -> Vec<&'static str> {
    let mut out: Vec<&str> = Vec::new();
    for t in TOKENS {
        if !out.contains(&t.group) {
            out.push(t.group);
        }
    }
    out
}

/// Every value, as a Markdown reference (docs/THEMES.md carries it).
pub fn reference() -> String {
    let mut out = String::new();
    for group in groups() {
        out.push_str(&format!("### {group}\n\n| Value | Kind | Default | What it changes |\n| --- | --- | --- | --- |\n"));
        for t in TOKENS.iter().filter(|t| t.group == group) {
            out.push_str(&format!("| `{}` | {} | `{}` | {} |\n", t.name(), kind_name(t.kind), t.default, t.label));
        }
        out.push('\n');
    }
    out
}

/// A prompt for making a theme with an AI assistant: the format, every value
/// and the rules, so what comes back imports as it is. It's only text; Project Night Sky
/// sends nothing anywhere.
pub fn ai_prompt(mood: &str) -> String {
    let mood = if mood.trim().is_empty() { "<describe the mood, colours or era you want>" } else { mood };
    let bases: Vec<String> = builtins().iter().map(|p| format!("\"{}\" ({})", p.id, p.name)).collect();
    let mut values = String::new();
    for group in groups() {
        values.push_str(&format!("{group}:\n"));
        for t in TOKENS.iter().filter(|t| t.group == group) {
            values.push_str(&format!("  {} ({}): {}\n", t.name(), kind_name(t.kind), t.label));
        }
    }
    format!(
        r##"Make a theme for Project Night Sky, a Windows controller with an anime-mecha wheel and a Dynamic-Island-style overlay. Reply with one theme.json file only.

The theme I want: {mood}

Format (JSON):
{{
  "format": 1,
  "id": "lowercase-with-dashes",
  "name": "Its name",
  "author": "",
  "description": "One line about it.",
  "extends": one of {bases},
  "modes": ["dark"] or ["light"] or ["dark", "light"],
  "accent": {{"from": "theme"}} or {{"from": "cover"}} or {{"from": "wallpaper"}},
  "tokens": {{ value name: value, ... }},
  "dark": {{ "tokens": {{ ... }} }}, "light": {{ "tokens": {{ ... }} }}
}}

The theme starts as the one it extends and changes only what it writes, so write the values the mood needs, not all of them.

Values (name, kind, what it changes):
{values}
Rules:
- Colours are #rrggbb. Numbers are plain numbers. A value may be "@another-name" to follow another value.
- Materials are glass, frost, solid or amoled.
- Text must read: ink on screen and panel at 7:1 or more, plate-ink on plate-shade at 4.5:1 or more, hot-ink on hot-shade and hot-lit at 4.5:1 or more, on-accent on accent at 7:1 or more.
- Keep the chosen plate clearly different from the other plates.
- One signal colour, for what is happening now. Keep it rare.
"##,
        bases = bases.join(", "),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_token_is_documented() {
        let (reference, prompt) = (reference(), ai_prompt("rainy city"));
        for t in TOKENS {
            assert!(reference.contains(&format!("`{}`", t.name())), "{}", t.field);
            assert!(prompt.contains(&t.name()), "{}", t.field);
            assert!(!t.label.is_empty());
        }
        assert!(prompt.contains("rainy city"));
    }

    #[test]
    fn the_written_reference_is_current() {
        const MARK: &str = "## Every value\n";
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/THEMES.md");
        let text = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        let (head, _) = text.split_once(MARK).unwrap();
        let current = format!("{head}{MARK}
{}", reference());
        if std::env::var_os("UPDATE_DOCS").is_some() {
            std::fs::write(file, current).unwrap();
        } else {
            assert!(text == current, "docs/THEMES.md is behind: run UPDATE_DOCS=1 cargo test -p nightsky-theme");
        }
    }
}
