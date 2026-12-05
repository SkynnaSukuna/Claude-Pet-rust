"""Export the original-author Easter egg from production PPM frames.

First run: cargo run --locked --example easter_preview -- target/easter-preview
Then run: python scripts/render-easter.py
Requires Pillow; does not open windows or change application settings.
"""

import argparse
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
CROP = (270, 260, 510, 446)
SCALE = 2


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, default=ROOT / "target/easter-preview")
    parser.add_argument("--output", type=Path, default=ROOT / "docs/images")
    args = parser.parse_args()
    paths = sorted((args.input / "author").glob("*.ppm"))
    if len(paths) != 170 or paths[77].name != "077.ppm":
        raise ValueError(f"Expected 170 sequential author frames, found {len(paths)}")

    def frame(path):
        with Image.open(path) as source:
            if source.size != (960, 480):
                raise ValueError(f"Unexpected source dimensions: {source.size}")
            image = source.convert("RGB").crop(CROP)
        return image.resize((image.width * SCALE, image.height * SCALE), Image.Resampling.NEAREST)

    args.output.mkdir(parents=True, exist_ok=True)
    still_path = args.output / "author-easter-egg.png"
    animation_path = args.output / "author-easter-egg.gif"
    still = frame(paths[77])
    still.save(still_path, optimize=True)
    frames = [frame(path) for path in paths[::2]]
    frames[0].save(
        animation_path,
        save_all=True,
        append_images=frames[1:],
        duration=100,
        loop=0,
        disposal=2,
        optimize=False,
    )
    with Image.open(still_path) as exported:
        assert exported.convert("RGB").tobytes() == still.tobytes()
    with Image.open(animation_path) as exported:
        duration = 0
        for index in range(exported.n_frames):
            exported.seek(index)
            duration += exported.info["duration"]
        assert exported.size == still.size and duration == 8500
    print(f"Author still: {still_path} ({still.width}x{still.height})")
    print(f"Author animation: {animation_path} (8.5 seconds, production render)")


if __name__ == "__main__":
    main()
