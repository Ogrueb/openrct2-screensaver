#!/usr/bin/env python3
"""Prices the lead's own session from its session history, for threads whose transcript is not in
the container (cloud threads started from 4 December 2026 run the lead's model loop outside it).

    python3 rewrite/tools/lead_usage.py --prices rewrite/tools/prices.json --out usage-lead.json \
        [--since ISO] [--until ISO] PAGE_OR_TSV [...]

Inputs, any mix:
- JSON files holding pages of the session-history tool's answer (list_events with kinds ["assistant"]):
  {"ccr": {"data": [...]}} or a bare list of events. Each assistant event carries the API message
  under assistant.internal_anthropic_catchall.message, with `id`, `model` and `usage`.
- TSV files with the header id, time, model, input, cache_write_5m, cache_write_1h, cache_read, output
  (one row per API message), for a lead that copies those numbers from the pages instead of saving them.

An API message appears once per content block with the same usage, so each message id is counted
once (the record with the largest output count), as score.py does. Prices as score.py's price().
"""
import argparse, csv, json, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import score  # noqa: E402


def from_events(events):
    for ev in events:
        a = ev.get("assistant") if isinstance(ev, dict) else None
        msg = ((a or {}).get("internal_anthropic_catchall") or {}).get("message") or {}
        usage, mid = msg.get("usage"), msg.get("id")
        if not usage or not mid or msg.get("model") in (None, "<synthetic>"):
            continue
        cc = usage.get("cache_creation") or {}
        yield {"id": mid, "time": a["internal_anthropic_catchall"].get("timestamp") or ev.get("created_at"),
               "model": score.base_model(msg["model"]),
               "input_tokens": int(usage.get("input_tokens") or 0),
               "cache_creation_input_tokens": int(usage.get("cache_creation_input_tokens") or 0),
               "cache_read_input_tokens": int(usage.get("cache_read_input_tokens") or 0),
               "output_tokens": int(usage.get("output_tokens") or 0),
               "cache_write_1h": int(cc.get("ephemeral_1h_input_tokens") or 0),
               "cache_write_5m": int(cc.get("ephemeral_5m_input_tokens") or 0)}


def from_tsv(path):
    with open(path, encoding="utf-8", newline="") as fh:
        for r in csv.DictReader(fh, delimiter="\t"):
            w5, w1 = int(r["cache_write_5m"]), int(r["cache_write_1h"])
            yield {"id": r["id"], "time": r["time"], "model": score.base_model(r["model"]),
                   "input_tokens": int(r["input"]), "cache_creation_input_tokens": w5 + w1,
                   "cache_read_input_tokens": int(r["cache_read"]), "output_tokens": int(r["output"]),
                   "cache_write_1h": w1, "cache_write_5m": w5}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("inputs", nargs="+")
    ap.add_argument("--prices", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--since")
    ap.add_argument("--until")
    args = ap.parse_args()
    prices = json.load(open(args.prices, encoding="utf-8"))
    since = score.parse_time(args.since) if args.since else None
    until = score.parse_time(args.until) if args.until else None
    best = {}
    for p in args.inputs:
        if p.endswith(".tsv"):
            recs = from_tsv(p)
        else:
            doc = json.load(open(p, encoding="utf-8"))
            recs = from_events(doc["ccr"]["data"] if isinstance(doc, dict) else doc)
        for r in recs:
            t = score.parse_time(r["time"])
            if (since and t < since) or (until and t > until):
                continue
            old = best.get(r["id"])
            if old is None or r["output_tokens"] > old["output_tokens"]:
                best[r["id"]] = r
    models, total, unpriced = {}, score.blank(), {}
    for r in best.values():
        cost = score.price(r, prices)
        if cost is None:
            unpriced[r["model"]] = unpriced.get(r["model"], 0) + 1
        score.add(models.setdefault(r["model"], score.blank()), r, cost)
        score.add(total, r, cost)
    out = {"since": args.since, "until": args.until, "source": "session history", "lead_metered": True,
           "messages_counted": len(best), "models": {m: score.finish(b) for m, b in sorted(models.items())},
           "total": score.finish(total), "cost_usd": total["cost_usd"], "unpriced_models": unpriced}
    Path(args.out).write_text(json.dumps(out, indent=1) + "\n", encoding="utf-8")
    print(f"lead_usage.py: {len(best)} messages, {total['tokens_total']:,} tokens, ${total['cost_usd']:.4f}; wrote {args.out}")


if __name__ == "__main__":
    main()
