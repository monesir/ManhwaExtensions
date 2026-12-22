import json
import sys
import urllib.request
from pathlib import Path

KEIYOUSHI_INDEX_URL = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.json"


def fetch_keiyoushi_domains() -> dict[str, str]:
    req = urllib.request.Request(
        KEIYOUSHI_INDEX_URL,
        headers={"User-Agent": "manhwaMCP-domain-sync/1.0"},
    )
    with urllib.request.urlopen(req, timeout=25) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    domains: dict[str, str] = {}
    for ext in data.get("extensionList", {}).get("extensions", []):
        pkg = ext.get("packageName", "")
        if not pkg.startswith("eu.kanade.tachiyomi.extension."):
            continue
        short_id = pkg.removeprefix("eu.kanade.tachiyomi.extension.")
        for src in ext.get("sources", []):
            url = (src.get("homeUrl") or "").strip().rstrip("/")
            if url:
                domains[short_id] = url
                break
    return domains


def sync_catalog(catalog_path: Path, domains: dict[str, str]) -> int:
    items = json.loads(catalog_path.read_text(encoding="utf-8"))
    changed = 0
    for item in items:
        eid = item.get("id")
        if eid in domains and domains[eid] != item.get("base_url"):
            print(f"Updated {eid}: {item.get('base_url')} -> {domains[eid]}")
            item["base_url"] = domains[eid]
            changed += 1
    if changed:
        catalog_path.write_text(
            json.dumps(items, indent=2, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )
    return changed


def main():
    domains = fetch_keiyoushi_domains()
    print(f"Fetched {len(domains)} domains from Keiyoushi.")
    catalog_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("catalog")
    total_changed = 0
    for cat_file in sorted(catalog_dir.glob("*.json")):
        total_changed += sync_catalog(cat_file, domains)
    print(f"Total catalog domain updates: {total_changed}")


if __name__ == "__main__":
    main()
