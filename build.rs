// Embed the application icon (resource id 1) into the Windows binary.
// Uses MinGW windres when available (the release toolchain); toolchains
// without it simply ship without the embedded icon and the platform
// layer falls back to the stock icon at runtime.
fn main() {
    println!("cargo:rerun-if-changed=assets/resource.rc");
    println!("cargo:rerun-if-changed=assets/promptforge.ico");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR set by cargo");
    let obj = format!("{out_dir}/resource.o");
    let candidates = ["x86_64-w64-mingw32-windres", "windres"];
    for tool in candidates {
        let status = std::process::Command::new(tool)
            .args(["assets/resource.rc", "-O", "coff", "-o", &obj])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .status();
        if let Ok(s) = status {
            if s.success() {
                println!("cargo:rustc-link-arg={obj}");
                return;
            }
        }
    }
    println!("cargo:warning=windres not found; building without embedded icon");
}
