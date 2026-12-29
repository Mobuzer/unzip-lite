//! 生成 zstd 测试样本（7-Zip 26.06 只能读 zstd 不能写）。
//! 用法：cargo run -p unzip-core --bin make_zst_fixtures -- m0_fixtures

use std::fs::File;
use std::io::copy;
use std::path::PathBuf;

fn zst_file(src: PathBuf, dst: PathBuf) {
    let mut input = File::open(&src).expect("打开源文件失败");
    let out = File::create(&dst).expect("创建输出文件失败");
    let mut encoder = zstd::stream::write::Encoder::new(out, 3).expect("初始化 zstd 编码器失败");
    copy(&mut input, &mut encoder).expect("压缩失败");
    encoder.finish().expect("完成 zstd 压缩失败");
    println!("生成 {}", dst.display());
}

fn main() {
    let fx = PathBuf::from(std::env::args().nth(1).expect("缺少 fixtures 目录"));
    zst_file(fx.join("tar_plain.tar"), fx.join("tar_zst.tar.zst"));
    zst_file(
        fx.join("src").join("hello.txt"),
        fx.join("single_hello.txt.zst"),
    );
}
