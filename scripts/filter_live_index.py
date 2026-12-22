import json
import sys
from pathlib import Path


KNOWN_CF_SITES = {
    "ar.alkhariqun", "ar.anyonemanga", "ar.areamanga", "ar.detectiveconanar",
    "ar.mangalek", "ar.mangalink", "ar.mangalionz", "ar.mangaspark", "ar.mangastarz",
    "en.boratscans", "en.brainrotcomics", "en.comicasura", "en.dragontea",
    "en.lhtranslation", "en.linkmanga", "en.manhuaus", "en.manhwatop",
    "en.meitoon", "en.ragescans", "en.ravenscans", "en.rizzcomic", "en.setsuscans",
}


def parse_test_results(path: Path):
    verified = set()
    cloudflare = set()
    partial = {}
    failed = {}

    for line in path.read_text(encoding="utf-8", errors="ignore").splitlines():
        if "|" not in line:
            continue
        parts = [p.strip() for p in line.split("|")]
        if len(parts) < 8:
            continue
        ext_id = parts[0]
        pop, lat, srch, det, ch, pg = parts[2:8]

        is_pop_ok = pop.startswith("pop=OK(")
        is_det_ok = det == "det=OK"
        is_ch_ok = ch.startswith("ch=OK(")
        is_pg_ok = pg.startswith("pg=OK(")

        if is_pop_ok and is_det_ok and is_ch_ok and is_pg_ok:
            verified.add(ext_id)
        elif (
            ext_id in KNOWN_CF_SITES
            or "HTTP 403" in line
            or "403" in pop
            or "403" in lat
            or "returned HTTP 4)" in line
            or "returned HTTP 40)" in line
        ):
            cloudflare.add(ext_id)
        elif is_pop_ok or is_ch_ok:
            partial[ext_id] = f"{pop} | {det} | {ch} | {pg}"
        else:
            failed[ext_id] = pop

    return verified, cloudflare, partial, failed


def main():
    dist_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("dist")
    results_path = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("dist/test_results.txt")

    all_index_path = dist_dir / "all.min.json"
    all_index = json.loads(all_index_path.read_text(encoding="utf-8"))
    verified_ids, cf_ids, partial, failed = parse_test_results(results_path)

    verified_entries = []
    cf_entries = []
    for entry in all_index["extensions"]:
        eid = entry["id"]
        if eid in verified_ids:
            e = dict(entry)
            e.pop("requires_cookie", None)
            verified_entries.append(e)
        elif eid in cf_ids:
            e = dict(entry)
            e["requires_cookie"] = True
            cf_entries.append(e)

    clean_index = {
        "schema_version": all_index["schema_version"],
        "generated_at": all_index["generated_at"],
        "extensions": verified_entries,
    }
    cf_index = {
        "schema_version": all_index["schema_version"],
        "generated_at": all_index["generated_at"],
        "extensions": cf_entries,
    }

    (dist_dir / "index.min.json").write_text(
        json.dumps(clean_index, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )
    (dist_dir / "cloudflare.min.json").write_text(
        json.dumps(cf_index, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )

    ar_ok = sum(1 for e in verified_entries if e["lang"] == "ar")
    en_ok = sum(1 for e in verified_entries if e["lang"] == "en")
    ar_cf = sum(1 for e in cf_entries if e["lang"] == "ar")
    en_cf = sum(1 for e in cf_entries if e["lang"] == "en")

    print(f"=== CLEAN LIVE-VERIFIED INDEX (dist/index.min.json): {len(verified_entries)} extensions (ar={ar_ok}, en={en_ok}) ===")
    print(f"=== CLOUDFLARE / COOKIE INDEX (dist/cloudflare.min.json): {len(cf_entries)} extensions (ar={ar_cf}, en={en_cf}) ===")
    print(f"=== EXCLUDED: partial={len(partial)}, dead/other={len(failed)} ===")


if __name__ == "__main__":
    main()
