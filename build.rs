use std::env;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::ZlibEncoder;

fn main() {
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/kasanediff.ico");
    println!("cargo:rerun-if-changed=native/pdfium.dll");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_OFFLINE");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));

    if env::var("CARGO_FEATURE_OFFLINE").is_ok() {
        let rc_src = std::fs::read_to_string("resources/app.rc")
            .expect("failed to read resources/app.rc");
        let rc_patched = rc_src
            .replace(
                "VALUE \"CompanyName\", \"deku\"",
                "VALUE \"CompanyName\", \"Local Tools\"",
            )
            .replace(
                "VALUE \"LegalCopyright\", \"Copyright (c) 2026 deku\"",
                "VALUE \"LegalCopyright\", \"MIT License\"",
            );
        assert!(
            rc_patched.contains("VALUE \"CompanyName\", \"Local Tools\""),
            "failed to patch CompanyName in offline app.rc"
        );
        assert!(
            rc_patched.contains("VALUE \"LegalCopyright\", \"MIT License\""),
            "failed to patch LegalCopyright in offline app.rc"
        );
        let rc_dst = out_dir.join("app_offline.rc");
        std::fs::copy("resources/kasanediff.ico", out_dir.join("kasanediff.ico"))
            .expect("failed to copy kasanediff.ico to OUT_DIR");
        std::fs::write(&rc_dst, rc_patched).expect("failed to write app_offline.rc");
        embed_resource::compile(&rc_dst, embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    } else {
        embed_resource::compile("resources/app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }

    let src_dll = PathBuf::from("native/pdfium.dll");
    let dst_zlib = out_dir.join("pdfium.dll.zlib");

    let mut input = BufReader::new(File::open(&src_dll).expect("failed to open native/pdfium.dll"));
    let output = File::create(&dst_zlib).expect("failed to create pdfium.dll.zlib");
    let mut encoder = ZlibEncoder::new(BufWriter::new(output), Compression::default());
    std::io::copy(&mut input, &mut encoder).expect("failed to compress pdfium.dll");
    encoder.finish().expect("failed to finish zlib stream");
}
