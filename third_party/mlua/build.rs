use std::env;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(rot_vm_layout)");
    println!("cargo:rerun-if-env-changed=LUAU_CFLAGS");
    println!("cargo:rerun-if-env-changed=LUAU_INCLUDE_DIRS");

    if env::var("TARGET").as_deref() != Ok("x86_64-unknown-linux-gnu") {
        return;
    }

    #[cfg(feature = "luau")]
    if env::var_os("LUAU_CFLAGS").is_none() && env::var_os("LUAU_INCLUDE_DIRS").is_none() {
        build_luau();
        return;
    }

    #[cfg(all(
        feature = "vm-canonical-pose-experiment",
        feature = "vendored",
        any(feature = "lua54", feature = "lua55"),
    ))]
    build_lua();
}

#[cfg(feature = "luau")]
fn build_luau() {
    use std::path::Path;

    const DEBUG: &str = "src/luau/rot_debug_frame.cpp";
    const POSE: &str = "src/table/rot_canonical_luau.cpp";
    const HEADERS: &str = "rot_vm_headers/luau-0.748";
    println!("cargo:rerun-if-changed={HEADERS}");
    println!("cargo:rerun-if-changed={DEBUG}");
    println!("cargo:rerun-if-changed={POSE}");

    let mut config = cc::Build::new();
    config
        .cpp(true)
        .std("c++17")
        .include(format!("{HEADERS}/VM/src"))
        .include(format!("{HEADERS}/VM/include"))
        .include(format!("{HEADERS}/Common/include"))
        .define("LUA_API", "extern \"C\"")
        .define(
            "LUA_VECTOR_SIZE",
            if cfg!(feature = "luau-vector4") { "4" } else { "3" },
        );

    let debug = Path::new(DEBUG).is_file();
    if debug {
        config.file(DEBUG);
    }
    if cfg!(feature = "vm-canonical-pose-experiment") {
        config.file(POSE);
    }
    if debug || cfg!(feature = "vm-canonical-pose-experiment") {
        config.compile("rot_luau_layout");
        println!("cargo:rustc-cfg=rot_vm_layout");
    }
}

#[cfg(all(
    feature = "vm-canonical-pose-experiment",
    feature = "vendored",
    any(feature = "lua54", feature = "lua55"),
))]
fn build_lua() {
    let headers = if cfg!(feature = "lua55") {
        "rot_vm_headers/lua-5.5.1"
    } else {
        "rot_vm_headers/lua-5.4.9"
    };
    const POSE: &str = "src/table/rot_canonical_lua.c";
    println!("cargo:rerun-if-changed={headers}");
    println!("cargo:rerun-if-changed={POSE}");
    cc::Build::new()
        .include(headers)
        .define("LUA_USE_LINUX", None)
        .file(POSE)
        .compile("rot_lua_layout");
    println!("cargo:rustc-cfg=rot_vm_layout");
}
