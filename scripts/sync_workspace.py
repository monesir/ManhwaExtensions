import glob
import os

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
crates = ["crates/ext-sdk", "crates/multisrc", "crates/ext-host", "crates/ext-cli"]
templates = sorted(
    p.replace("\\", "/")
    for p in glob.glob("templates/*", root_dir=ROOT)
    if os.path.exists(os.path.join(ROOT, p, "Cargo.toml"))
)
sources = sorted(
    p.replace("\\", "/")
    for p in glob.glob("sources/*/*", root_dir=ROOT)
    if os.path.exists(os.path.join(ROOT, p, "Cargo.toml"))
)
members = crates + templates + sources
m_str = ",\n".join(f'    "{m}"' for m in members)

toml = f'''[workspace]
resolver = "2"
members = [
{m_str},
]

[workspace.package]
version = "0.1.0"
edition = "2024"
license = "Apache-2.0"

[workspace.dependencies]
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
scraper = "0.23"
url = "2"
thiserror = "2"
wasmi = "0.44"
reqwest = {{ version = "0.12", default-features = false, features = ["blocking", "rustls-tls", "gzip", "brotli", "deflate", "cookies"] }}
clap = {{ version = "4", features = ["derive"] }}
sha2 = "0.10"
hex = "0.4"
aes = "0.8"
cbc = "0.1"
base64 = "0.22"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
'''
with open(os.path.join(ROOT, "Cargo.toml"), "w", encoding="utf-8", newline="\n") as f:
    f.write(toml)
print(f"Updated Cargo.toml with {len(templates)} templates + {len(sources)} standalone sources!")
