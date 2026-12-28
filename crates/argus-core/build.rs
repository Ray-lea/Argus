#[path = "../../build-support/packed-text.rs"]
mod packed_text;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    packed_text::catalogs("native", &[("", "native")]);
}
