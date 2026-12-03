#!/usr/bin/env python3

import argparse
import os
import sys
import urllib.error
import urllib.request
from pathlib import Path

BASE_URL = (
    "https://github.com/pwd491/csweb/releases/download/continuous"
)

TIMEOUT_SECONDS = 60


def download(filename: str, output: Path, force: bool = False):
    url = f"{BASE_URL}/{filename}"

    output.parent.mkdir(parents=True, exist_ok=True)

    if not force and output.exists() and output.stat().st_size > 0:
        print(f"CSWeb already exists: {output}")
        return

    temporary = output.with_suffix(output.suffix + ".tmp")

    try:
        request = urllib.request.Request(
            url,
            headers={"User-Agent": "Mozilla/5.0"}
        )

        with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
            with open(temporary, "wb") as file:
                while True:
                    chunk = response.read(1024 * 1024)
                    if not chunk:
                        break
                    file.write(chunk)

        if temporary.stat().st_size == 0:
            raise RuntimeError("Downloaded file is empty")

        os.replace(temporary, output)

        print(f"Downloaded: {output}")

    except Exception:
        temporary.unlink(missing_ok=True)
        raise


def main():
    parser = argparse.ArgumentParser()

    parser.add_argument("--file", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument(
        "--force",
        action="store_true",
        help="download even if the output file already exists",
    )

    args = parser.parse_args()

    try:
        download(args.file, Path(args.output), args.force)
    except urllib.error.HTTPError as error:
        print(f"CSWeb download failed: {error}", file=sys.stderr)
        # no prebuilt binary for this platform
        return 2 if error.code == 404 else 1
    except Exception as error:
        print(f"CSWeb download failed: {error}", file=sys.stderr)
        return 1

    return 0


if __name__ == "__main__":
    sys.exit(main())