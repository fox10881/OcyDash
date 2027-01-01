//! Embeds the Windows application icon + version info via the .rc script.
//! Locates the Windows SDK's rc.exe automatically if it isn't on PATH.
//!
//! The requireAdministrator manifest is embedded only in release builds
//! (or when OCYDASH_EMBED_MANIFEST=1 is set). Cargo also links the resource
//! into the `cargo test` harness binary, which would then fail to launch
//! unelevated with error 740. Debug builds omit the manifest; run them from
//! an elevated shell when exercising the sensor/display paths.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=assets/ocydash.rc");
    println!("cargo:rerun-if-changed=assets/ocydash.ico");
    println!("cargo:rerun-if-changed=assets/ocydash.manifest");
    println!("cargo:rerun-if-env-changed=OCYDASH_EMBED_MANIFEST");

    if which_on_path("rc.exe").is_none()
        && let Some(dir) = sdk_rc_dir()
    {
        let path = std::env::var("PATH").unwrap_or_default();
        // safe: the build-script process is still single-threaded here
        unsafe { std::env::set_var("PATH", format!("{dir};{path}")) };
    }

    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut nums = [0u32; 4];
    for (slot, part) in nums.iter_mut().take(3).zip(version.split(['.', '-', '+'])) {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        *slot = digits.parse().unwrap_or(0);
    }
    let ver_str = format!("{}.{}.{}.{}", nums[0], nums[1], nums[2], nums[3]);

    let embed_manifest = std::env::var("PROFILE").as_deref() == Ok("release")
        || matches!(
            std::env::var("OCYDASH_EMBED_MANIFEST").as_deref(),
            Ok("1" | "true" | "TRUE" | "yes" | "YES")
        );
    let mut params = vec![
        format!("APP_VER_MAJOR={}", nums[0]),
        format!("APP_VER_MINOR={}", nums[1]),
        format!("APP_VER_PATCH={}", nums[2]),
        format!("APP_VER_BUILD={}", nums[3]),
        format!("APP_VER_STR=\"{ver_str}\""),
    ];
    if embed_manifest {
        params.push("EMBED_MANIFEST".into());
    }
    if let Err(e) = embed_resource::compile("assets/ocydash.rc", params).manifest_required() {
        panic!("failed to compile assets/ocydash.rc: {e}");
    }
}

fn which_on_path(name: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join(name))
            .find(|f| f.exists())
    })
}

/// Newest Windows Kits 10 bin\<ver>\x64 dir containing rc.exe.
fn sdk_rc_dir() -> Option<String> {
    let kits = std::path::Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut vers: Vec<String> = std::fs::read_dir(kits)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    // numeric compare - lexicographic puts "10.0.9200" above "10.0.17763"
    vers.sort_by(|a, b| {
        let parts =
            |s: &str| -> Vec<u64> { s.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
        parts(a).cmp(&parts(b))
    });
    vers.reverse();
    for v in vers {
        let dir = format!(r"C:\Program Files (x86)\Windows Kits\10\bin\{v}\x64");
        if std::path::Path::new(&dir).join("rc.exe").exists() {
            return Some(dir);
        }
    }
    None
}
