#!/usr/bin/env python3
"""Rebuild the embedded PatPat hand from its original five-frame PNG.

Requires Python 3.10+ and Pillow (verified with Pillow 12.3.0).
Resource authors: LopyMine and nikita51, LGPL-3.0-only.
See THIRD_PARTY_NOTICES.md and licenses/ for provenance and license texts.

    python scripts/rebuild-patpat.py --check
    python scripts/rebuild-patpat.py
"""
from __future__ import annotations

import argparse
import hashlib
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "assets" / "patpat-hand-source.png"
OUTPUT = ROOT / "src" / "patpat-hand.rgba"
SOURCE_SHA256 = "37d5164171b237631712d4d876f0998fca250d7308b7a265d15d24054181c896"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Verify the embedded file without writing it")
    args = parser.parse_args()
    if hashlib.sha256(SOURCE.read_bytes()).hexdigest() != SOURCE_SHA256:
        parser.error("Source PNG differs from the documented original")
    with Image.open(SOURCE) as source:
        if source.size != (560, 112):
            parser.error(f"Expected a 560x112 sprite sheet, got {source.size}")
        source = source.convert("RGBA")
        result = b"".join(
            source.crop((frame * 112, 0, (frame + 1) * 112, 112))
            .resize((32, 32), Image.Resampling.LANCZOS)
            .tobytes()
            for frame in range(5)
        )
    if len(result) != 5 * 32 * 32 * 4:
        parser.error("Unexpected RGBA resource size")
    if args.check:
        if not OUTPUT.is_file() or OUTPUT.read_bytes() != result:
            parser.error("Embedded RGBA differs; rebuild it with this script")
        print("PatPat resource verified:", hashlib.sha256(result).hexdigest())
    else:
        OUTPUT.write_bytes(result)
        print("PatPat resource rebuilt:", hashlib.sha256(result).hexdigest())


if __name__ == "__main__":
    main()
