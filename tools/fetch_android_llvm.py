#!/usr/bin/env python3
"""Fetch and verify ARM64 LLVM 18.1.8 (clang + ld.lld) for on-device Android builds."""

import argparse
import hashlib
import os
import posixpath
import shutil
import tempfile
import urllib.request
import zipfile
from pathlib import Path

APK_URL = "https://github.com/whovian64/pocket-native/releases/download/v0.6.6/pocket-native.apk"
LLVM_ZIP_ENTRY = "assets/llvm-18.1.8-android.zip"
LLVM_ZIP_SHA256 = "081ace64ec1d34f510e39cac291d2a42f6bfe98e775d0bff76002d3d3b876614"
MARKER_NAME = ".llvm-18.1.8-verified"

LICENSE_MAP = {
    "LICENSE-llvm.txt": "LLVM.txt",
    "LICENSE-clang.txt": "CLANG.txt",
    "LICENSE-lld.txt": "LLD.txt",
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(1 << 20)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def run_self_test(repo_root: Path) -> None:
    if len(LLVM_ZIP_SHA256) != 64 or any(c not in "0123456789abcdef" for c in LLVM_ZIP_SHA256):
        raise AssertionError("Invalid LLVM_ZIP_SHA256 constant")
    inc_dir = repo_root / "android/app/src/main/assets/llvm-include"
    math_h = inc_dir / "math.h"
    string_h = inc_dir / "string.h"
    if not math_h.is_file() or not string_h.is_file():
        raise AssertionError(f"Missing freestanding shim headers in {inc_dir}")
    math_txt = math_h.read_text(encoding="utf-8")
    string_txt = string_h.read_text(encoding="utf-8")
    for sym in ("sqrtf", "sqrt", "fabsf", "fabs"):
        if sym not in math_txt:
            raise AssertionError(f"math.h missing {sym}")
    for sym in ("memcpy", "memmove", "memset", "memcmp"):
        if sym not in string_txt:
            raise AssertionError(f"string.h missing {sym}")
    print("fetch_android_llvm self-test passed")


def is_cached(out_dir: Path) -> bool:
    marker = out_dir / MARKER_NAME
    binary = out_dir / "libeclipse_llvm.so"
    include_dir = out_dir / "include"
    if not (marker.is_file() and binary.is_file() and include_dir.is_dir()):
        return False
    return marker.read_text(encoding="utf-8").strip() == LLVM_ZIP_SHA256 and any(include_dir.glob("*.h"))


def download_and_extract(out_dir: Path) -> None:
    if is_cached(out_dir):
        print(f"Using cached LLVM 18.1.8 in {out_dir}")
        return

    stage = out_dir.parent / f".{out_dir.name}.staging"
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True, exist_ok=True)
    (stage / "include").mkdir(parents=True, exist_ok=True)
    (stage / "licenses").mkdir(parents=True, exist_ok=True)

    try:
        with tempfile.TemporaryDirectory(prefix="eclipse-llvm-") as tmp_dir:
            tmp_root = Path(tmp_dir)
            apk_path = tmp_root / "pocket-native.apk"
            zip_path = tmp_root / "llvm-18.1.8-android.zip"

            print(f"Downloading {APK_URL} ...")
            req = urllib.request.Request(APK_URL, headers={"User-Agent": "PokemonEclipse-CI"})
            with urllib.request.urlopen(req, timeout=180) as resp, apk_path.open("wb") as out_f:
                shutil.copyfileobj(resp, out_f, length=1 << 20)

            with zipfile.ZipFile(apk_path, "r") as apk_zip:
                if LLVM_ZIP_ENTRY not in apk_zip.namelist():
                    raise RuntimeError(f"{LLVM_ZIP_ENTRY} not found in downloaded APK")
                with apk_zip.open(LLVM_ZIP_ENTRY, "r") as src_f, zip_path.open("wb") as dst_f:
                    shutil.copyfileobj(src_f, dst_f, length=1 << 20)

            actual_sha = sha256_file(zip_path)
            if actual_sha != LLVM_ZIP_SHA256:
                raise RuntimeError(
                    f"LLVM zip SHA-256 mismatch: expected {LLVM_ZIP_SHA256}, got {actual_sha}"
                )

            found_bin = False
            with zipfile.ZipFile(zip_path, "r") as llvm_zip:
                for info in llvm_zip.infolist():
                    if info.is_dir():
                        continue
                    norm = posixpath.normpath(info.filename)
                    if norm.startswith("/") or norm.startswith(".."):
                        raise RuntimeError(f"Unsafe zip path: {info.filename}")
                    if norm == "bin/llvm":
                        dst = stage / "libeclipse_llvm.so"
                        with llvm_zip.open(info, "r") as src_f, dst.open("wb") as dst_f:
                            shutil.copyfileobj(src_f, dst_f, length=1 << 20)
                        os.chmod(dst, 0o755)
                        found_bin = True
                    elif norm.startswith("include/") and norm.endswith(".h") and "/" not in norm[len("include/"):]:
                        dst = stage / "include" / Path(norm).name
                        with llvm_zip.open(info, "r") as src_f, dst.open("wb") as dst_f:
                            shutil.copyfileobj(src_f, dst_f, length=1 << 20)
                    elif norm in LICENSE_MAP:
                        dst = stage / "licenses" / LICENSE_MAP[norm]
                        with llvm_zip.open(info, "r") as src_f, dst.open("wb") as dst_f:
                            shutil.copyfileobj(src_f, dst_f, length=1 << 20)

            if not found_bin:
                raise RuntimeError("bin/llvm missing from llvm-18.1.8-android.zip")

        (stage / MARKER_NAME).write_text(LLVM_ZIP_SHA256 + "\n", encoding="utf-8")
        if out_dir.exists():
            shutil.rmtree(out_dir)
        stage.rename(out_dir)
        print(f"Extracted verified LLVM 18.1.8 to {out_dir}")
    finally:
        if stage.exists():
            shutil.rmtree(stage, ignore_errors=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out-dir", type=Path, help="Output directory for extracted ARM64 LLVM artifacts")
    parser.add_argument("--self-test", action="store_true", help="Verify checked-in freestanding headers and constants")
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    if args.self_test:
        run_self_test(repo_root)
    if args.out_dir:
        download_and_extract(args.out_dir.resolve())
    if not args.self_test and not args.out_dir:
        parser.error("specify --out-dir and/or --self-test")


if __name__ == "__main__":
    main()
