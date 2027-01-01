//! 生成多格式解压基准样本：ZIP / 7Z / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / TAR.ZST。
//!
//! 用法：
//!   bench_gen <out_dir> <small_files> <small_bytes> <large_files> <large_mib> <formats>
//! 其中 formats 为逗号分隔的格式标识：zip,7z,tar,tar.gz,tar.bz2,tar.xz,tar.zst。

use std::fs::File;
use std::io::{self, BufWriter, Cursor, Write};
use std::path::{Path, PathBuf};

struct Config {
    small_files: usize,
    small_bytes: usize,
    large_files: usize,
    large_bytes: usize,
}

fn small_data(index: usize, len: usize) -> Vec<u8> {
    let unit =
        format!("UnzipLite benchmark small file sample {index}. 多文件解压资源与速度基准。\n");
    let unit = unit.as_bytes();
    let mut buf = vec![0u8; len];
    let mut pos = 0;
    while pos < len {
        let n = unit.len().min(len - pos);
        buf[pos..pos + n].copy_from_slice(&unit[..n]);
        pos += n;
    }
    buf
}

fn fill_large(buf: &mut [u8], seed: u64) {
    let mut state = 0x9E37_79B9_7F4A_7C15u64 ^ seed.wrapping_mul(0xD1B5_4A32_D192_ED03);
    for chunk in buf.chunks_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let bytes = state.to_le_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
}

fn for_each_file<F>(cfg: &Config, mut on_file: F) -> io::Result<()>
where
    F: FnMut(&str, &[u8]) -> io::Result<()>,
{
    for i in 0..cfg.small_files {
        let data = small_data(i, cfg.small_bytes);
        let name = format!("small/{:02}/file_{:05}.txt", i % 50, i);
        on_file(&name, &data)?;
    }
    let mut large = vec![0u8; cfg.large_bytes];
    for j in 0..cfg.large_files {
        fill_large(&mut large, 42 + j as u64);
        let name = format!("large/big_{:02}.bin", j);
        on_file(&name, &large)?;
    }
    Ok(())
}

fn write_zip(path: &Path, cfg: &Config) -> io::Result<()> {
    let file = File::create(path)?;
    let mut zw = zip::ZipWriter::new(BufWriter::new(file));
    for_each_file(cfg, |name, data| {
        let opts = if name.starts_with("large/") {
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .compression_level(Some(1))
        } else {
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .compression_level(Some(6))
        };
        zw.start_file(name, opts)
            .map_err(|e| io::Error::other(e.to_string()))?;
        zw.write_all(data)?;
        Ok(())
    })?;
    let mut w = zw.finish().map_err(|e| io::Error::other(e.to_string()))?;
    w.flush()?;
    Ok(())
}

fn write_7z(path: &Path, cfg: &Config) -> io::Result<()> {
    let mut writer =
        sevenz_rust2::ArchiveWriter::create(path).map_err(|e| io::Error::other(e.to_string()))?;
    // 基准主要衡量解压与读写，不必用最高压缩级别拖慢样本生成。
    writer.set_content_methods(vec![
        sevenz_rust2::encoder_options::Lzma2Options::from_level(1).into(),
    ]);
    for_each_file(cfg, |name, data| {
        let entry = sevenz_rust2::ArchiveEntry::new_file(name);
        writer
            .push_archive_entry(entry, Some(Cursor::new(data.to_vec())))
            .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(())
    })?;
    writer.finish()?;
    Ok(())
}

fn write_tar_to<W: Write>(writer: W, cfg: &Config) -> io::Result<W> {
    let mut builder = tar::Builder::new(writer);
    for_each_file(cfg, |name, data| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(1_700_000_000);
        header.set_cksum();
        builder.append_data(&mut header, name, data)?;
        Ok(())
    })?;
    builder.into_inner()
}

fn write_tar(path: &Path, cfg: &Config) -> io::Result<()> {
    let file = BufWriter::new(File::create(path)?);
    let mut w = write_tar_to(file, cfg)?;
    w.flush()?;
    Ok(())
}

fn write_tar_gz(path: &Path, cfg: &Config) -> io::Result<()> {
    let file = BufWriter::new(File::create(path)?);
    let enc = flate2::write::GzEncoder::new(file, flate2::Compression::new(1));
    let enc = write_tar_to(enc, cfg)?;
    let mut w = enc.finish()?;
    w.flush()?;
    Ok(())
}

fn write_tar_bz2(path: &Path, cfg: &Config) -> io::Result<()> {
    let file = BufWriter::new(File::create(path)?);
    let enc = bzip2::write::BzEncoder::new(file, bzip2::Compression::new(1));
    let enc = write_tar_to(enc, cfg)?;
    let mut w = enc.finish()?;
    w.flush()?;
    Ok(())
}

fn write_tar_xz(path: &Path, cfg: &Config) -> io::Result<()> {
    let file = BufWriter::new(File::create(path)?);
    let enc = xz2::write::XzEncoder::new(file, 1);
    let enc = write_tar_to(enc, cfg)?;
    let mut w = enc.finish()?;
    w.flush()?;
    Ok(())
}

fn write_tar_zst(path: &Path, cfg: &Config) -> io::Result<()> {
    let file = BufWriter::new(File::create(path)?);
    let enc = zstd::stream::write::Encoder::new(file, 1)?;
    let enc = write_tar_to(enc, cfg)?;
    let mut w = enc.finish()?;
    w.flush()?;
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 7 {
        eprintln!(
            "usage: bench_gen <out_dir> <small_files> <small_bytes> <large_files> <large_mib> <formats>"
        );
        std::process::exit(2);
    }
    let out_dir = PathBuf::from(&args[1]);
    let small_files: usize = args[2].parse().expect("small_files");
    let small_bytes: usize = args[3].parse().expect("small_bytes");
    let large_files: usize = args[4].parse().expect("large_files");
    let large_mib: usize = args[5].parse().expect("large_mib");
    let cfg = Config {
        small_files,
        small_bytes,
        large_files,
        large_bytes: large_mib * 1024 * 1024,
    };
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        eprintln!("create out dir failed: {e}");
        std::process::exit(1);
    }
    for raw in args[6].split(',') {
        let fmt = raw.trim().to_ascii_lowercase();
        let (file_name, result): (&str, io::Result<()>) = match fmt.as_str() {
            "zip" => (
                "multi-bench.zip",
                write_zip(&out_dir.join("multi-bench.zip"), &cfg),
            ),
            "7z" => (
                "multi-bench.7z",
                write_7z(&out_dir.join("multi-bench.7z"), &cfg),
            ),
            "tar" => (
                "multi-bench.tar",
                write_tar(&out_dir.join("multi-bench.tar"), &cfg),
            ),
            "tar.gz" | "tgz" => (
                "multi-bench.tar.gz",
                write_tar_gz(&out_dir.join("multi-bench.tar.gz"), &cfg),
            ),
            "tar.bz2" | "tbz2" => (
                "multi-bench.tar.bz2",
                write_tar_bz2(&out_dir.join("multi-bench.tar.bz2"), &cfg),
            ),
            "tar.xz" | "txz" => (
                "multi-bench.tar.xz",
                write_tar_xz(&out_dir.join("multi-bench.tar.xz"), &cfg),
            ),
            "tar.zst" | "tzst" => (
                "multi-bench.tar.zst",
                write_tar_zst(&out_dir.join("multi-bench.tar.zst"), &cfg),
            ),
            other => {
                eprintln!("unknown format: {other}");
                std::process::exit(2);
            }
        };
        match result {
            Ok(()) => {
                let bytes = std::fs::metadata(out_dir.join(file_name))
                    .map(|m| m.len())
                    .unwrap_or(0);
                println!("generated {fmt} {file_name} {bytes}");
            }
            Err(e) => {
                eprintln!("generate {fmt} failed: {e}");
                std::process::exit(1);
            }
        }
    }
}
