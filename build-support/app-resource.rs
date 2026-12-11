use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// The version information, and for the app the icon, of one program.
pub struct Program<'a> {
    /// The Cargo binary that gets it.
    pub bin: &'a str,
    /// What Windows shows for the file; None for the product name.
    pub description: Option<&'a str>,
    pub icon: bool,
    /// The version the build shows.
    pub version: &'a str,
    /// The last part of the numeric file version.
    pub build: u16,
}

pub fn configure(program: &Program) {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let package = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let root = package
        .ancestors()
        .find(|dir| dir.join("resources/app.json").is_file())
        .expect("resources/app.json above the package");
    let manifest = root.join("resources/app.json");
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let version = program.version;
    let numeric = format!(
        "{},{}",
        version.split(['-', '+']).next().unwrap().replace('.', ","),
        program.build
    );
    let quote = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let icon = if program.icon {
        let icon = root
            .join("resources/icons/icon.ico")
            .canonicalize()
            .unwrap();
        println!("cargo:rerun-if-changed={}", icon.display());
        format!("1 ICON \"{}\"\n", quote(&icon.display().to_string()))
    } else {
        String::new()
    };
    let product = metadata["productName"].as_str().unwrap();
    let resource = format!(
        "#pragma code_page(65001)\n#include <windows.h>\n{}1 VERSIONINFO\nFILEVERSION {}\nPRODUCTVERSION {}\nFILEOS VOS_NT_WINDOWS32\nFILETYPE VFT_APP\nBEGIN\n BLOCK \"StringFileInfo\"\n BEGIN\n BLOCK \"040904B0\"\n BEGIN\n VALUE \"ProductName\", \"{}\\0\"\n VALUE \"FileDescription\", \"{}\\0\"\n VALUE \"FileVersion\", \"{}\\0\"\n VALUE \"ProductVersion\", \"{}\\0\"\n VALUE \"CompanyName\", \"{}\\0\"\n VALUE \"LegalCopyright\", \"{}\\0\"\n END\n END\n BLOCK \"VarFileInfo\"\n BEGIN\n VALUE \"Translation\", 0x409, 1200\n END\nEND\n",
        icon,
        numeric,
        numeric,
        quote(product),
        quote(program.description.unwrap_or(product)),
        version,
        version,
        quote(metadata["publisher"].as_str().unwrap()),
        quote(metadata["copyright"].as_str().unwrap())
    );
    // The compiled resource is named after this file: one per program.
    let file = out.join(Path::new(program.bin).with_extension("rc"));
    fs::write(&file, resource).unwrap();
    embed_resource::compile_for(file, [program.bin], embed_resource::NONE)
        .manifest_required()
        .expect("compile native application resources");
}
