//! What a file is, for showing it: by its ending first, and for the rest by
//! whether its first bytes are text. And text itself, whatever it's kept as.

/// At most this much of a text is read and shown.
pub const MOST_TEXT: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Picture,
    Drawing,
    Pdf,
    Markdown,
    Json,
    Table,
    /// Text, coloured as that language is.
    Text(Lang),
    /// Not known by its ending: text if it reads as text.
    Maybe,
    /// Shown as a card: its picture or icon, and what's known of it.
    Card,
}

/// How a language is written, as far as colouring it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    /// No colours at all.
    Plain,
    /// `//` and `/* */`, braces: C, Rust, JavaScript, C#, Go, Java…
    Braces,
    /// `#` comments: Python, shell, YAML, TOML, PowerShell…
    Hash,
    /// `--` comments: SQL, Lua.
    Dashes,
    /// Tags: HTML, XML.
    Tags,
    /// `;` and `#` comments, `[sections]`.
    Ini,
    Json,
}

/// What's shown for a file called `name`.
pub fn of(name: &str) -> Kind {
    let lower = name.to_lowercase();
    let Some((stem, ending)) = lower.rsplit_once('.') else {
        return match lower.as_str() {
            "makefile" | "dockerfile" | "gemfile" | "justfile" => Kind::Text(Lang::Hash),
            _ => Kind::Maybe,
        };
    };
    if stem.is_empty() {
        // `.gitignore` and its like.
        return Kind::Maybe;
    }
    match ending {
        "png" | "jpg" | "jpeg" | "jpe" | "jfif" | "gif" | "bmp" | "dib" | "webp" | "heic" | "heif" | "avif" | "jxl" | "tif" | "tiff" | "ico" | "jxr" | "wdp" | "dds" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf" | "rw2" => Kind::Picture,
        "svg" => Kind::Drawing,
        "pdf" => Kind::Pdf,
        "md" | "markdown" | "mdx" | "mkd" => Kind::Markdown,
        "json" | "geojson" | "webmanifest" | "ipynb" => Kind::Json,
        "jsonc" | "json5" | "jsonl" | "ndjson" => Kind::Text(Lang::Json),
        "csv" | "tsv" => Kind::Table,
        "txt" | "log" | "text" | "nfo" | "srt" | "vtt" | "lrc" | "rst" | "adoc" | "tex" | "diff" | "patch" => Kind::Text(Lang::Plain),
        "rs" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "cc" | "hpp" | "hh" | "cs" | "java" | "kt" | "kts" | "go" | "swift" | "dart" | "scala" | "php" | "css" | "scss" | "less" | "hlsl" | "glsl" | "frag" | "vert" | "wgsl" | "gradle" | "zig" | "proto" | "m" | "mm" => Kind::Text(Lang::Braces),
        "py" | "pyw" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "psd1" | "rb" | "pl" | "r" | "yml" | "yaml" | "toml" | "mk" | "cmake" | "nix" | "ex" | "exs" | "graphql" | "tf" => Kind::Text(Lang::Hash),
        "sql" | "lua" | "luau" | "hs" | "elm" => Kind::Text(Lang::Dashes),
        "html" | "htm" | "xml" | "xaml" | "xhtml" | "vue" | "svelte" | "plist" | "csproj" | "vcxproj" | "props" | "targets" | "resx" => Kind::Text(Lang::Tags),
        "ini" | "cfg" | "conf" | "inf" | "reg" | "editorconfig" | "desktop" | "url" | "properties" => Kind::Text(Lang::Ini),
        "bat" | "cmd" | "vbs" | "ahk" | "lock" | "env" | "sln" => Kind::Text(Lang::Plain),
        // Known not to be text, so not read to find out.
        "exe" | "dll" | "sys" | "msi" | "zip" | "7z" | "rar" | "gz" | "xz" | "zst" | "iso" | "img" | "vhd" | "vhdx" | "mp4" | "mkv" | "webm" | "mov" | "avi" | "wmv" | "mp3" | "flac" | "wav" | "m4a" | "ogg" | "opus" | "aac" | "wma" | "docx" | "xlsx"
        | "pptx" | "doc" | "xls" | "ppt" | "odt" | "ods" | "odp" | "epub" | "ttf" | "otf" | "woff" | "woff2" | "lnk" | "db" | "sqlite" | "bin" | "dat" | "pdb" | "obj" | "lib" | "psd" | "blend" | "gguf" | "safetensors" | "onnx" => Kind::Card,
        _ => Kind::Maybe,
    }
}

/// Text from a file's bytes: UTF-8 or UTF-16, or Windows' old Western
/// letters when it's neither; none when it isn't text. `cut`: there's more
/// of the file, so a letter may be cut in two at the end.
pub fn text_of(bytes: &[u8], cut: bool) -> Option<String> {
    let wide = |b: &[u8], read: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| read([c[0], c[1]])).collect::<Vec<_>>());
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some(wide(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some(wide(rest, u16::from_be_bytes));
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    // A nought is in no text; a few other control letters may be (colours
    // in a log), but not many.
    let odd = bytes.iter().filter(|&&b| b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1B)).count();
    if bytes.contains(&0) || odd * 200 > bytes.len() {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(t) => Some(t.to_string()),
        Err(e) if cut && bytes.len() - e.valid_up_to() < 4 => Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()),
        Err(_) => {
            // Mostly plain letters, with some from the old Western set.
            let high = bytes.iter().filter(|b| **b >= 0x80).count();
            (high * 4 < bytes.len()).then(|| bytes.iter().map(|b| western(*b)).collect())
        }
    }
}

/// A letter of Windows-1252.
fn western(b: u8) -> char {
    const HIGH: [char; 32] =
        ['€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ'];
    if (0x80..0xA0).contains(&b) { HIGH[usize::from(b - 0x80)] } else { char::from(b) }
}

/// "812 bytes", "1.2 MB".
pub fn size_words(bytes: u64) -> String {
    let units = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return if bytes == 1 { "1 byte".into() } else { format!("{bytes} bytes") };
    }
    let mut n = bytes as f64 / 1024.0;
    let mut unit = 0;
    while n >= 999.5 && unit + 1 < units.len() {
        n /= 1024.0;
        unit += 1;
    }
    if n < 9.95 { format!("{n:.1} {}", units[unit]) } else { format!("{n:.0} {}", units[unit]) }
}

/// 12,480.
pub fn count_words(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn by_their_endings() {
        assert_eq!(of("Beach.JPG"), Kind::Picture);
        assert_eq!(of("report.final.pdf"), Kind::Pdf);
        assert_eq!(of("README.md"), Kind::Markdown);
        assert_eq!(of("main.rs"), Kind::Text(Lang::Braces));
        assert_eq!(of("Makefile"), Kind::Text(Lang::Hash));
        assert_eq!(of("film.mkv"), Kind::Card);
        assert_eq!(of(".gitignore"), Kind::Maybe);
        assert_eq!(of("LICENSE"), Kind::Maybe);
        assert_eq!(of("thing.weird"), Kind::Maybe);
    }

    #[test]
    fn text_however_its_kept() {
        assert_eq!(text_of(b"plain\r\n", false).as_deref(), Some("plain\r\n"));
        assert_eq!(text_of(&[0xEF, 0xBB, 0xBF, b'a'], false).as_deref(), Some("a"));
        assert_eq!(text_of(&[0xFF, 0xFE, b'h', 0, b'i', 0], false).as_deref(), Some("hi"));
        assert_eq!(text_of(&[0xFE, 0xFF, 0, b'h', 0, b'i'], false).as_deref(), Some("hi"));
        assert_eq!(text_of(b"a caf\xE9 \x96 open", false).as_deref(), Some("a café – open"));
        // Cut in the middle of an é.
        assert_eq!(text_of(&"aé".as_bytes()[..2], true).as_deref(), Some("a"));
        assert_eq!(text_of(b"MZ\x90\0\x03\0\0\0", false), None);
        assert_eq!(text_of(&[1, 2, 3, 4, 5, 6, b'a'], false), None);
        assert_eq!(text_of(b"", false).as_deref(), Some(""));
    }

    #[test]
    fn sizes_and_counts_in_words() {
        assert_eq!([size_words(1), size_words(812), size_words(1536), size_words(1_258_291), size_words(50 << 20), size_words(3 << 30), size_words(1023 << 10)], ["1 byte", "812 bytes", "1.5 KB", "1.2 MB", "50 MB", "3.0 GB", "1.0 MB"]);
        assert_eq!([count_words(7), count_words(999), count_words(1000), count_words(1_234_567)], ["7", "999", "1,000", "1,234,567"]);
    }
}
