//! Static guard test ensuring `rp-transport` never invokes write, delete, move, or rename APIs
//! against a connected phone.

use std::fs;
use std::path::Path;

const FORBIDDEN_PATTERNS: &[&str] = &[
    "CreateObjectWithProperties",
    "CreateObjectWithPropertiesAndData",
    "Delete(",
    ".Delete(",
    "SetValues(",
    ".Move(",
    "STGM_WRITE",
    "STGM_READWRITE",
    "GENERIC_WRITE",
    "WPD_COMMAND_OBJECT_MANAGEMENT_DELETE",
    "WPD_COMMAND_OBJECT_MANAGEMENT_MOVE",
    "WPD_COMMAND_OBJECT_MANAGEMENT_CREATE",
    "WPD_COMMAND_OBJECT_PROPERTIES_SET",
    "\"push\"",
    "rm -",
    "mv \"",
    "mkdir ",
];

fn strip_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for line in source.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        if let Some((code, _comment)) = line.split_once("//") {
            out.push_str(code);
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

#[test]
fn transport_sources_contain_no_write_or_delete_calls() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let entries = fs::read_dir(&src_dir).expect("read rp-transport/src");
    let mut checked = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let content = fs::read_to_string(&path).expect("read source file");
        let code_only = strip_comments(&content);
        for pattern in FORBIDDEN_PATTERNS {
            assert!(
                !code_only.contains(pattern),
                "forbidden write/delete token `{pattern}` found in {}",
                path.display()
            );
        }
        checked += 1;
    }

    assert!(checked >= 5, "expected at least 5 transport source files");
}
