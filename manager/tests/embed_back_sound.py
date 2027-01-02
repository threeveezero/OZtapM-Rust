"""Convert the user's provided WAV to one Rust-only pending source file.

No resynthesis or extra audio: the embedded bytes are the original WAV exactly.
Run with the WAV path explicitly; active app/src and the WAV are never changed.
"""
from pathlib import Path
import hashlib
import io
import sys
import wave


def main():
    source = Path(sys.argv[1])
    data = source.read_bytes()
    if len(data) > 2 * 1024 * 1024:
        raise ValueError("Back sound must be a short WAV under 2 MiB")
    with wave.open(io.BytesIO(data)) as audio:
        if audio.getnframes() / audio.getframerate() > 10:
            raise ValueError("Back sound must be at most 10 seconds")
        print(f"WAV: {audio.getnchannels()} channel(s), {audio.getframerate()} Hz, "
              f"{audio.getnframes() / audio.getframerate():.3f}s")
    output = Path(__file__).resolve().parents[2] / "updates/menu_back.rs"
    if output.exists():
        raise FileExistsError(f"Refusing to overwrite pending file {output}")
    digest = hashlib.sha256(data).hexdigest()
    lines = [f"// User-provided menu-back WAV; embedded verbatim ({len(data)} bytes).",
             f"// SHA-256: {digest}",
             "pub const WAV: &[u8] = &["]
    for offset in range(0, len(data), 24):
        lines.append("    " + ", ".join(str(byte) for byte in data[offset:offset + 24]) + ",")
    lines.append("];\n")
    output.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    print(f"Created {output}; original WAV unchanged. SHA-256: {digest}")


if __name__ == "__main__":
    main()
