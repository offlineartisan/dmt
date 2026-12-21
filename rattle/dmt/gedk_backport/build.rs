use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_RATTLE");
    if env::var_os("CARGO_FEATURE_RATTLE").is_none() {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir
        .join("../../..")
        .canonicalize()
        .expect("resolve repo root");
    let proto_dir = repo_root.join("prototypes");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    for rel in [
        "dmt/BUILD.bazel",
        "dmt/src/lib.rt",
        "dmt/specs/Lib.antt",
        "dmt/proofs/Lib.antt",
        "dmt/base/BUILD.bazel",
        "dmt/base/src/lib.rt",
        "dmt/base/specs/Lib.antt",
        "dmt/base/proofs/DmtTheorems.antt",
        "dmt/base/proofs/Invariants.antt",
        "dmt/base/proofs/Lib.antt",
        "dmt/opt/BUILD.bazel",
        "dmt/opt/src/lib.rt",
        "dmt/opt/specs/Lib.antt",
        "dmt/opt/proofs/Invariants.antt",
        "dmt/opt/proofs/Lib.antt",
    ] {
        println!("cargo:rerun-if-changed={}", proto_dir.join(rel).display());
    }

    let status = Command::new("bazel")
        .current_dir(&proto_dir)
        .args([
            "build",
            "//dmt:dmt_bridge",
            "//dmt/base:dmt_base",
            "//dmt/opt:dmt_opt",
            "//dmt:libdmt_rattle.so",
        ])
        .status()
        .expect("invoke bazel build //dmt:libdmt_rattle.so");
    assert!(
        status.success(),
        "bazel build //dmt:libdmt_rattle.so failed"
    );

    let built_so = proto_dir.join("bazel-bin/dmt/libdmt_rattle.so");
    let staged_so = out_dir.join("libdmt_rattle.so");
    let _ = fs::remove_file(&staged_so);
    fs::copy(&built_so, &staged_so).expect("copy libdmt_rattle.so");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=dylib=dmt_rattle");
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", out_dir.display());
}
