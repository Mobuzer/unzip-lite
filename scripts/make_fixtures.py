"""生成 M0 验证用的压缩包样本。

用法：python scripts/make_fixtures.py <输出目录> <rar-reader 源码目录>
示例：python scripts/make_fixtures.py m0_fixtures D:\\A1\\rust\\cargo\\registry\\src\\index.crates.io-xxxx\\rar-reader-0.1.0
"""
import os
import shutil
import subprocess
import sys
import zipfile

SEVEN_ZIP = r"D:\Software\7-Zip\7z.exe"


def run_7z(args, cwd=None):
    cmd = [SEVEN_ZIP] + args
    subprocess.run(cmd, cwd=cwd, check=True, stdout=subprocess.DEVNULL)


def make_src(src):
    if os.path.isdir(src):
        shutil.rmtree(src)
    os.makedirs(os.path.join(src, "中文资料"))
    os.makedirs(os.path.join(src, "数据"))
    os.makedirs(os.path.join(src, "empty"))
    with open(os.path.join(src, "hello.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("你好，UnzipLite！\nhello world\n")
    with open(os.path.join(src, "中文资料", "说明.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("这是中文路径测试文件。\n")
    data = bytes(((i * 37 + 11) % 256) for i in range(200_000))
    with open(os.path.join(src, "数据", "data.bin"), "wb") as f:
        f.write(data)


def add_all_from_src(out_path, fmt_args, extra=(), src="."):
    if os.path.exists(out_path):
        os.remove(out_path)
    run_7z(["a", *fmt_args, *extra, out_path, "*"], cwd=src)


def make_gbk_zip(out):
    """手工构造 GBK 文件名、未设置 UTF-8 标志位的 ZIP。"""
    path = os.path.join(out, "zip_gbk.zip")
    entries = [
        ("中文文件.txt", "GBK 文件名测试\n".encode("utf-8"), None),
        ("目录/子文件.txt", "子目录里的中文文件\n".encode("utf-8"), None),
    ]
    # 用等长 ASCII 占位名写入，再把占位名替换成 GBK 字节（局部头与中央目录都替换）
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as zf:
        placeholder = {}
        for i, (name, content, _) in enumerate(entries):
            gbk = name.encode("gbk")
            fake = ("x%d" % i).ljust(len(gbk), "x")[: len(gbk)]
            placeholder[fake.encode()] = gbk
            zi = zipfile.ZipInfo(fake)
            zi.compress_type = zipfile.ZIP_DEFLATED
            zf.writestr(zi, content)
    with open(path, "rb") as f:
        raw = f.read()
    for fake, gbk in placeholder.items():
        assert len(fake) == len(gbk)
        raw = raw.replace(fake, gbk)
    with open(path, "wb") as f:
        f.write(raw)


def make_evil_zip(out):
    path = os.path.join(out, "evil_traversal.zip")
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("../evil.txt", "should never be written outside\n")
        zf.writestr("../../evil2.txt", "should never be written outside\n")
        zf.writestr("ok.txt", "normal file\n")


def make_corrupt_zip(out):
    path = os.path.join(out, "corrupt.zip")
    with open(os.path.join(out, "src", "hello.txt"), "rb") as f:
        data = f.read()
    with open(path, "wb") as f:
        f.write(b"PK\x03\x04" + data[:40])


def main():
    out = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "m0_fixtures")
    rar_src = os.path.abspath(sys.argv[2]) if len(sys.argv) > 2 else ""
    os.makedirs(out, exist_ok=True)
    src = os.path.join(out, "src")
    make_src(src)

    # ZIP：普通、ZipCrypto、AES-256
    add_all_from_src(os.path.join(out, "zip_plain.zip"), ["-tzip"], src=src)
    add_all_from_src(os.path.join(out, "zip_zipcrypto.zip"), ["-tzip", "-p123456", "-mem=ZipCrypto"], src=src)
    add_all_from_src(os.path.join(out, "zip_aes256.zip"), ["-tzip", "-p123456", "-mem=AES256"], src=src)
    make_gbk_zip(out)
    make_evil_zip(out)
    make_corrupt_zip(out)

    # 7Z：普通、仅数据加密、数据+文件名加密
    add_all_from_src(os.path.join(out, "sevenz_plain.7z"), ["-t7z"], src=src)
    add_all_from_src(os.path.join(out, "sevenz_aes.7z"), ["-t7z", "-p123456", "-mhe=off"], src=src)
    add_all_from_src(os.path.join(out, "sevenz_aes_hdr.7z"), ["-t7z", "-p123456", "-mhe=on"], src=src)

    # TAR 系列：先打 tar，再分别套一层压缩流
    tar_plain = os.path.join(out, "tar_plain.tar")
    add_all_from_src(tar_plain, ["-ttar"], src=src)
    for name, fmt in [
        ("tar_gz.tar.gz", "-tgzip"),
        ("tar_bz2.tar.bz2", "-tbzip2"),
        ("tar_xz.tar.xz", "-txz"),
    ]:
        dst = os.path.join(out, name)
        if os.path.exists(dst):
            os.remove(dst)
        run_7z(["a", fmt, dst, tar_plain], cwd=out)
    # 说明：本机 7-Zip 26.06 只能读 zstd 不能写，tar_zst.tar.zst / single_hello.txt.zst
    # 由 Rust 小工具 make_zst_fixtures 生成（同样调用 zstd 官方 C 库）

    # 单文件流：压缩 src/hello.txt（gzip / bzip2 / xz；zst 见 make_zst_fixtures）
    hello = os.path.join(src, "hello.txt")
    for name, fmt in [
        ("single_hello.txt.gz", "-tgzip"),
        ("single_hello.txt.bz2", "-tbzip2"),
        ("single_hello.txt.xz", "-txz"),
    ]:
        dst = os.path.join(out, name)
        if os.path.exists(dst):
            os.remove(dst)
        run_7z(["a", fmt, dst, hello], cwd=src)

    # RAR 样本：直接取 rar-reader 自带的 libarchive 测试样本
    if rar_src:
        fixtures = os.path.join(rar_src, "tests", "fixtures", "libarchive")
        picks = {
            "test_read_format_rar_compress_normal.rar": "rar4_normal.rar",
            "test_read_format_rar_unicode.rar": "rar4_unicode.rar",
            "test_read_format_rar_encryption_data.rar": "rar4_encrypted.rar",
            "test_read_format_rar5_stored.rar": "rar5_stored.rar",
            "test_read_format_rar5_compressed.rar": "rar5_compressed.rar",
            "test_read_format_rar5_multiple_files.rar": "rar5_multiple_files.rar",
            "test_read_format_rar5_encrypted.rar": "rar5_encrypted.rar",
            "test_read_format_rar5_encrypted_filenames.rar": "rar5_encrypted_names.rar",
        }
        for src_name, dst_name in picks.items():
            shutil.copyfile(os.path.join(fixtures, src_name), os.path.join(out, dst_name))

    print("fixtures ready:", out)
    for f in sorted(os.listdir(out)):
        p = os.path.join(out, f)
        if os.path.isfile(p):
            print(f"  {f}  {os.path.getsize(p)} bytes")


if __name__ == "__main__":
    main()
