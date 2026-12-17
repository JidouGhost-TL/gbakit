#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn git_output(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parse_formatkit_version() -> String {
    let workspace_toml = Path::new("../../Cargo.toml");
    if let Ok(contents) = fs::read_to_string(workspace_toml) {
        for line in contents.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("formatkit-core") {
                if let Some(eq_idx) = rest.find('=') {
                    let rhs = rest[eq_idx + 1..].trim();
                    if let Some(start) = rhs.find('"') {
                        let after = &rhs[start + 1..];
                        if let Some(end) = after.find('"') {
                            let ver = after[..end].trim_start_matches(['=', '^', '~', '>', '<', ' ']);
                            if !ver.is_empty() {
                                return ver.to_string();
                            }
                        }
                    }
                }
            }
        }
    }
    "0.1.17".to_string()
}

fn resolve_git_dir(repo_root: &Path) -> Option<PathBuf> {
    let dot_git = repo_root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        let contents = fs::read_to_string(&dot_git).ok()?;
        let gitdir = contents.trim().strip_prefix("gitdir:")?.trim();
        let path = Path::new(gitdir);
        return Some(if path.is_absolute() {
            path.to_path_buf()
        } else {
            repo_root.join(path)
        });
    }
    None
}

fn emit_git_rerun_hints(repo_root: &Path) {
    let Some(git_dir) = resolve_git_dir(repo_root) else {
        return;
    };
    let head_path = git_dir.join("HEAD");
    if !head_path.exists() {
        return;
    }
    println!("cargo:rerun-if-changed={}", head_path.display());

    if let Ok(head_contents) = fs::read_to_string(&head_path) {
        if let Some(ref_rel) = head_contents.trim().strip_prefix("ref:") {
            let ref_rel = ref_rel.trim();
            // In a worktree, refs live in the common git dir (`commondir`) if not in `git_dir`.
            let direct_ref = git_dir.join(ref_rel);
            if direct_ref.exists() {
                println!("cargo:rerun-if-changed={}", direct_ref.display());
            } else if let Ok(common_rel) = fs::read_to_string(git_dir.join("commondir")) {
                let common_dir = git_dir.join(common_rel.trim());
                let common_ref = common_dir.join(ref_rel);
                if common_ref.exists() {
                    println!("cargo:rerun-if-changed={}", common_ref.display());
                }
                let packed_refs = common_dir.join("packed-refs");
                if packed_refs.exists() {
                    println!("cargo:rerun-if-changed={}", packed_refs.display());
                }
            } else {
                let packed_refs = git_dir.join("packed-refs");
                if packed_refs.exists() {
                    println!("cargo:rerun-if-changed={}", packed_refs.display());
                }
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    emit_git_rerun_hints(Path::new("../.."));

    let git_commit = git_output(&["rev-parse", "--short=16", "HEAD"]).unwrap_or_default();
    let git_dirty = Command::new("git")
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .map(|o| o.status.success() && !o.stdout.is_empty())
        .unwrap_or(false);

    let target = env::var("TARGET").unwrap_or_else(|_| "unknown".to_string());
    let profile = env::var("PROFILE").unwrap_or_else(|_| "unknown".to_string());
    let formatkit_version = parse_formatkit_version();

    println!("cargo:rustc-env=GBAKIT_GIT_COMMIT={git_commit}");
    println!("cargo:rustc-env=GBAKIT_GIT_DIRTY={git_dirty}");
    println!("cargo:rustc-env=GBAKIT_TARGET={target}");
    println!("cargo:rustc-env=GBAKIT_PROFILE={profile}");
    println!("cargo:rustc-env=GBAKIT_FORMATKIT_VERSION={formatkit_version}");
}
