//! Builds QuickJS, for the work that pages give it if there is a compiler that can do that.

use std::env;
use std::path::Path;
use std::process::Command;

/// Which parts of the engine real scripts use how much. `tools/engine.sh` makes it.
const PROFILE: &str = "quickjs.profdata";
const SOURCES: [&str; 4] = ["libregexp.c", "libunicode.c", "quickjs.c", "dtoa.c"];

fn main() {
    println!("cargo:rerun-if-changed=quickjs");
    println!("cargo:rerun-if-changed={PROFILE}");
    println!("cargo:rerun-if-env-changed=OCELOT_PLAIN_ENGINE");

    let mut build = with_profile().unwrap_or_else(cc::Build::new);
    build
        .extra_warnings(false)
        .flag_if_supported("-Wno-implicit-const-int-float-conversion")
        .define("_GNU_SOURCE", None)
        .files(SOURCES.map(|name| Path::new("quickjs").join(name)));
    if env::var_os("CARGO_FEATURE_DISABLE_ASSERTIONS").is_some() {
        build.define("NDEBUG", None);
    }
    build.compile("libquickjs.a");

    choose_bindings();

    // Some processors need help with numbers of 64 bits.
    let atomics = env::var("CARGO_CFG_TARGET_HAS_ATOMIC").unwrap_or_default();
    if !atomics.split(',').any(|size| size == "64") {
        println!("cargo:rustc-link-lib=atomic");
    }
}

/// Clang with the profile. Nothing if it is not installed or too old for it, if the user chose a compiler, or if the
/// engine does not have to be fast.
fn with_profile() -> Option<cc::Build> {
    let target = env::var("TARGET").ok()?;
    let chosen = [
        "CC".to_owned(),
        format!("CC_{target}"),
        format!("CC_{}", target.replace('-', "_")),
        "OCELOT_PLAIN_ENGINE".to_owned(),
    ];
    let is_fast = env::var("OPT_LEVEL").is_ok_and(|level| level != "0");
    let is_for_here = env::var("HOST").is_ok_and(|host| host == target);
    if !is_fast || !is_for_here || chosen.iter().any(|name| env::var_os(name).is_some()) {
        return None;
    }
    let profile = env::current_dir().ok()?.join(PROFILE);
    let flag = format!("-fprofile-use={}", profile.display());
    if !can_read(&flag) {
        println!(
            "cargo:warning=QuickJS is slower without a recent Clang, which can read {PROFILE}"
        );
        return None;
    }
    let mut build = cc::Build::new();
    // A newer QuickJS still profits from a profile of an older one, as far as they are the same.
    build
        .compiler("clang")
        .flag(&flag)
        .flag("-Wno-backend-plugin");
    Some(build)
}

/// Whether Clang is there and knows this flag. It warns that the profile is not about an empty file, which `cc` would take
/// for a no.
fn can_read(flag: &str) -> bool {
    let out = env::var("OUT_DIR").expect("Cargo says where to put files");
    let mut clang = Command::new("clang");
    clang.args([flag, "-O2", "-x", "c", "-c", "/dev/null", "-o"]);
    clang.arg(Path::new(&out).join("probe.o"));
    clang.output().is_ok_and(|output| output.status.success())
}

/// Tells `src/lib.rs` which of the files with the functions of QuickJS to use.
fn choose_bindings() {
    let target = env::var("TARGET").expect("Cargo says what it builds for");
    let out = env::var("OUT_DIR").expect("Cargo says where to put files");
    let choice = format!("macro_rules! bindings_env {{ (\"TARGET\") => {{ \"{target}\" }}; }}");
    std::fs::write(Path::new(&out).join("bindings.rs"), choice).expect("The folder is there");
}
