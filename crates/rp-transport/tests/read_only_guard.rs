//! Static guard test enforcing that browsing/scanning transports remain strictly read-only,
//! and that permanent device deletion (`Delete(` / `GENERIC_WRITE`) is ONLY permitted inside the
//! dedicated `delete_object_permanently` function invoked after Recycle Bin confirmation.

use std::fs;
use std::path::Path;

const ALWAYS_FORBIDDEN: &[&str] = &[
    "CreateObjectWithProperties",
    "CreateObjectWithPropertiesAndData",
    "SetValues(",
    ".Move(",
    "STGM_WRITE",
    "STGM_READWRITE",
    "WPD_COMMAND_OBJECT_MANAGEMENT_MOVE",
    "WPD_COMMAND_OBJECT_MANAGEMENT_CREATE",
    "WPD_COMMAND_OBJECT_PROPERTIES_SET",
    "\"push\"",
    "rm -",
    "mv \"",
    "mkdir ",
];

const RECYCLE_BIN_ONLY: &[&str] = &[".Delete(", "GENERIC_WRITE"];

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
fn transport_sources_gate_writes_strictly_to_recycle_bin_delete() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let entries = fs::read_dir(&src_dir).expect("read rp-transport/src");
    let mut checked = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let content = fs::read_to_string(&path).expect("read source file");
        let code_only = strip_comments(&content);

        for pattern in ALWAYS_FORBIDDEN {
            assert!(
                !code_only.contains(pattern),
                "forbidden write/rename token `{pattern}` found in {}",
                path.display()
            );
        }

        // Only `mtp_wpd.rs::delete_object_permanently` may reference `.Delete(` or `GENERIC_WRITE`.
        if name == "mtp_wpd.rs" {
            let marker = "fn delete_object_permanently";
            let (before, after_opt) = code_only
                .split_once(marker)
                .expect("mtp_wpd.rs must define delete_object_permanently");
            assert!(
                !before.contains("GENERIC_WRITE") || before.matches("GENERIC_WRITE").count() == 1,
                "GENERIC_WRITE import/use appeared unexpectedly before delete_object_permanently"
            );
            assert!(
                !before.contains(".Delete("),
                ".Delete( must only appear inside delete_object_permanently"
            );
            // Only the function body itself (up to `fn open_session`) may invoke Delete / GENERIC_WRITE.
            let (_, tail) = after_opt
                .split_once("fn open_session")
                .expect("open_session follows delete_object_permanently");
            for pattern in RECYCLE_BIN_ONLY {
                assert!(
                    !tail.contains(pattern),
                    "`{pattern}` must not leak outside delete_object_permanently"
                );
            }
            assert!(
                !tail.contains("GENERIC_WRITE"),
                "normal WPD open_session must remain strictly GENERIC_READ"
            );
        } else {
            for pattern in RECYCLE_BIN_ONLY {
                assert!(
                    !code_only.contains(pattern),
                    "delete token `{pattern}` found outside mtp_wpd.rs in {}",
                    path.display()
                );
            }
        }
        checked += 1;
    }

    assert!(checked >= 5, "expected at least 5 transport source files");
}
