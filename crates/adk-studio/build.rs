//! Puts the UI where the binary embeds it.
//!
//! The binary embeds the built UI. In the repository it is `ui/dist`, outside
//! this crate; a published crate cannot reach outside itself, so a release
//! copies the UI into `ui-dist/` (scripts/package-release.sh). This script
//! takes whichever exists, the repository's first, and copies it into
//! `$OUT_DIR/ui`, which is what `local_host::EmbeddedUi` reads. Cargo cannot see
//! a folder outside the crate change, so it is watched here too. Without a
//! built UI the binary still builds, says so, and serves `ADK_STUDIO_UI`.

use std::path::{Path, PathBuf};

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repository = manifest.join("../../ui/dist");
    let packaged = manifest.join("ui-dist");
    for watched in [&repository, &packaged] {
        println!("cargo:rerun-if-changed={}", watched.display());
    }
    println!("cargo:rerun-if-env-changed=ADK_STUDIO_ADK_SOURCE");
    println!("cargo:rerun-if-env-changed=ADK_STUDIO_ADK_UI_SOURCE");

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("ui");
    let _ = std::fs::remove_dir_all(&out);
    let source = [&repository, &packaged].into_iter().find(|dir| dir.join("index.html").is_file());
    match source {
        Some(source) => copy_dir(source, &out).expect("copy the built UI"),
        None => {
            std::fs::create_dir_all(&out).expect("create the UI folder");
            println!(
                "cargo:warning=No built UI (ui/dist or ui-dist), so this binary has no UI. Run `npm ci && npm run build` \
                 in ui/ and build again, or set ADK_STUDIO_UI to a built UI at run time."
            );
        }
    }
}
