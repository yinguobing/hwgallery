//! 编译随仓库携带的 libheif + libde265（静态库），让 HEIC 解码内置在 hwgallery 二进制里。
//! 依赖构建机有 cmake 和 C++ 编译器；产物在 OUT_DIR，不依赖系统 libheif/运行时工具。

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn run(cmd: &mut Command, what: &str) {
    let out = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap_or_else(|e| panic!("运行 {what} 失败（缺 cmake/C++ 工具链？）: {e}"));
    if !out.status.success() {
        let _ = std::io::Write::write_all(&mut std::io::stderr(), &out.stdout);
        let _ = std::io::Write::write_all(&mut std::io::stderr(), &out.stderr);
        panic!("{what} 失败：{}", out.status);
    }
}

fn configure_build_install(src: &Path, build: &Path, prefix: &Path, args: &[&str], what: &str) {
    let mut cfg = Command::new("cmake");
    cfg.arg("-S")
        .arg(src)
        .arg("-B")
        .arg(build)
        .arg("-DCMAKE_BUILD_TYPE=Release")
        .arg("-DBUILD_SHARED_LIBS=OFF")
        .arg("-DCMAKE_POSITION_INDEPENDENT_CODE=ON")
        .arg(format!("-DCMAKE_INSTALL_PREFIX={}", prefix.display()))
        .args(args);
    run(&mut cfg, &format!("配置 {what}"));

    let jobs = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .to_string();
    let mut build_cmd = Command::new("cmake");
    build_cmd.arg("--build").arg(build).arg("-j").arg(&jobs);
    run(&mut build_cmd, &format!("编译 {what}"));

    let mut install = Command::new("cmake");
    install.arg("--install").arg(build);
    run(&mut install, &format!("安装 {what}"));
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=third_party/libheif");
    println!("cargo:rerun-if-changed=third_party/libde265");

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let prefix = out.join("heif-prefix");
    let lib_dir = prefix.join("lib");
    let libheif = lib_dir.join("libheif.a");
    let libde265 = lib_dir.join("libde265.a");

    if !(libheif.exists() && libde265.exists()) {
        let de265_src = manifest.join("third_party/libde265");
        let heif_src = manifest.join("third_party/libheif");
        configure_build_install(
            &de265_src,
            &out.join("build-de265"),
            &prefix,
            &[
                "-DENABLE_SDL=OFF",
                "-DENABLE_ENCODER=OFF",
                "-DENABLE_SHERLOCK265=OFF",
                "-DENABLE_DECODER=ON",
            ],
            "libde265",
        );
        let prefix_arg = format!("-DCMAKE_PREFIX_PATH={}", prefix.display());
        configure_build_install(
            &heif_src,
            &out.join("build-heif"),
            &prefix,
            &[
                &prefix_arg,
                "-DENABLE_PLUGIN_LOADING=OFF",
                "-DWITH_LIBDE265=ON",
                "-DWITH_X265=OFF",
                "-DWITH_X264=OFF",
                "-DWITH_OpenH264_DECODER=OFF",
                "-DWITH_AOM_DECODER=OFF",
                "-DWITH_AOM_ENCODER=OFF",
                "-DWITH_DAV1D=OFF",
                "-DWITH_SvtEnc=OFF",
                "-DWITH_RAV1E=OFF",
                "-DWITH_KVAZAAR=OFF",
                "-DWITH_UVG266=OFF",
                "-DWITH_VVDEC=OFF",
                "-DWITH_VVENC=OFF",
                "-DWITH_JPEG_DECODER=OFF",
                "-DWITH_JPEG_ENCODER=OFF",
                "-DWITH_OpenJPEG_ENCODER=OFF",
                "-DWITH_OpenJPEG_DECODER=OFF",
                "-DWITH_FFMPEG_DECODER=OFF",
                "-DWITH_OPENJPH_ENCODER=OFF",
                "-DWITH_LIBSHARPYUV=OFF",
                "-DWITH_UNCOMPRESSED_CODEC=OFF",
                "-DWITH_WEBCODECS=OFF",
                "-DWITH_EXAMPLES=OFF",
                "-DWITH_GDK_PIXBUF=OFF",
                "-DWITH_REDUCED_VISIBILITY=OFF",
                "-DBUILD_TESTING=OFF",
                "-DBUILD_DOCUMENTATION=OFF",
            ],
            "libheif",
        );
        if !libheif.exists() || !libde265.exists() {
            panic!("libheif/libde265 静态库构建完成但未找到产物");
        }
    }

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=static=heif");
    println!("cargo:rustc-link-lib=static=de265");
    println!("cargo:rustc-link-lib=dylib=stdc++");
    println!("cargo:rustc-link-lib=dylib=pthread");
    println!("cargo:rustc-link-lib=dylib=m");
    println!("cargo:rustc-link-lib=dylib=dl");
}
