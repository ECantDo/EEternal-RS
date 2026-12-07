use std::path::Path;
use std::{env, fs};

fn main() {
	build_fathom();

	// Re-run this script only when the params file changes.
	println!("cargo:rerun-if-changed=build/params.csv");
	let text = fs::read_to_string("build/params.csv").expect("`build/params.csv` is missing");

	let mut out = String::new();

	for line in text.lines().skip(1) {
		let line = line.trim();
		if line.is_empty() {
			continue;
		}

		let cols: Vec<&str> = line.split(',').map(|c| c.trim()).collect();

		if cols.len() < 3 {
			panic!("bad row: {line}");
		}

		let (name, value, ty) = (cols[0], cols[1], cols[2]);

		// `PARAM_<NAME>=...` in the environment replaces the csv value, so a tuner can build
		// variants without editing the file.
		println!("cargo:rerun-if-env-changed=PARAM_{name}");
		let overridden = env::var(format!("PARAM_{name}")).ok();
		let value = overridden.as_deref().unwrap_or(value);

		out.push_str(&format!("pub const {name}: {ty} = {value};\n"));
	}

	let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("generated_params.rs");
	fs::write(dest, out).unwrap();
}

/// Syzygy tablebases: compile Fathom (deps/fathom, MIT) and tell the crate with `cfg(syzygy)`. Not on wasm
/// (no files to map) or without the `syzygy` feature.
fn build_fathom() {
	println!("cargo::rustc-check-cfg=cfg(syzygy)");
	println!("cargo:rerun-if-changed=deps/fathom");
	let wasm = env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32");
	if env::var("CARGO_FEATURE_SYZYGY").is_err() || wasm {
		return;
	}
	cc::Build::new()
		.file("deps/fathom/tbprobe.c")
		.include("deps/fathom")
		.define("TB_NO_HELPER_API", None)
		.opt_level(3)
		.warnings(false)
		.compile("fathom");
	println!("cargo:rustc-cfg=syzygy");
}
