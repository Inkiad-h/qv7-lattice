//! Winget answers from a program of its own. For Windows to pass the calls on, a
//! description of winget's interface must lie beside each program that asks.
use std::path::{Path, PathBuf};

const FILE: &str = "Microsoft.Management.Deployment.winmd";

fn main() {
    let from = Path::new("describes").join(FILE);
    println!("cargo::rerun-if-changed={}", from.display());
    println!("cargo::rerun-if-changed=build.rs");
    // Finished programs lie in the folder that has the folder `build`.
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    let build = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).expect("it lies in the folder of the build");
    std::fs::copy(&from, build.with_file_name(FILE)).expect("the description can be copied");
}
