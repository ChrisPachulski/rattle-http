//! Cargo builds `rules/src/plain/`, and Rattle the `.rt` files of `rules/src/`. They are the same code but for the contracts.

/// The lines of code, without contracts, comments, and how they are laid out.
fn code(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(line) = rest.lines().next() {
        let trimmed = line.trim();
        let word = trimmed.split([' ', '(', ';']).next().unwrap();
        if ["ghost", "ensures", "requires", "prove!"].contains(&word) {
            // Up to the end of its braces, and of a `ghost` line's other ones.
            let (mut depth, mut end) = (0, 0);
            for (at, c) in rest.char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                let is_over = depth == 0 && if word == "ghost" || word == "prove!" { c == ';' || c == ',' } else { c == '}' };
                if is_over {
                    end = at + 1;
                    break;
                }
            }
            assert!(end > 0, "{line}");
            rest = &rest[end..];
            continue;
        }
        if !trimmed.starts_with("//") && !trimmed.starts_with("#![dialect") && !["#[never_panics]", "#[total]"].contains(&trimmed) {
            out.push_str(trimmed);
        }
        rest = rest.get(line.len() + 1..).unwrap_or("");
    }
    out.split_whitespace().collect::<String>()
}

#[test]
fn twins_are_the_same() {
    for name in ["answer", "method", "table"] {
        let read = |path: String| std::fs::read_to_string(path).unwrap();
        let proved = read(format!("../rules/src/{name}.rt"));
        let plain = read(format!("../rules/src/plain/{name}.rs"));
        assert!(!plain.contains("ensures"));
        // Only contracts use the model of a type.
        let proved = code(&proved).replace("usestd::marker::Model;", "").replace("implModelforTable{}", "");
        let plain = code(&plain);
        assert!(plain.len() > 150);
        assert!(proved == plain, "{name}");
    }
}
