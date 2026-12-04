#!/usr/bin/env python3
"""Total and price the token usage of a pilot run from Claude Code session transcripts.

    score.py --since <ISO time> --prices prices.json --attempts attempts.jsonl --out usage.json
             [--until <ISO time>] [--projects-dir ~/.claude/projects] [--session <id> ...]

Reads every *.jsonl under the projects directory (session transcripts and their
subagents/*.jsonl), keeps assistant records stamped at or after --since, and counts each API
message once (records are de-duplicated by message id; a message split over several transcript
lines carries the same usage on each). Per model it totals four counts:

    input_tokens, cache_creation_input_tokens, cache_read_input_tokens, output_tokens

Usage is attributed to functions from attempts.jsonl. A message belongs to an attempt when
  - the attempt line names the transcript it ran in ("session": "<session id>"), as the packet
    pipeline's workers do, or
  - the message's time stamp falls inside the attempt's [start, end] (single-conversation runs).
What matches no attempt is reported as overhead. Everything is priced from prices.json.

The stop rule for a run is `tokens_total` (the four counts summed over all models).
"""
import argparse, collections, datetime, glob, json, os, sys

COUNTS = ("input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens")


def parse_time(s):
    s = s.strip()
    if s.endswith("Z"):
        s = s[:-1] + "+00:00"
    t = datetime.datetime.fromisoformat(s)
    if t.tzinfo is None:
        t = t.replace(tzinfo=datetime.timezone.utc)
    return t


def base_model(model):
    """claude-fable-5-2[1m] and dated ids price as their base model."""
    m = (model or "unknown").split("[")[0]
    return m


def read_messages(projects_dir, since, until, sessions):
    """One entry per API message id: the record with the largest output count wins."""
    best = {}
    files = sorted(glob.glob(os.path.join(projects_dir, "**", "*.jsonl"), recursive=True))
    for path in files:
        try:
            fh = open(path, encoding="utf-8", errors="replace")
        except OSError:
            continue
        with fh:
            for line in fh:
                if '"usage"' not in line:
                    continue
                try:
                    d = json.loads(line)
                except ValueError:
                    continue
                msg = d.get("message")
                if d.get("type") != "assistant" or not isinstance(msg, dict):
                    continue
                usage = msg.get("usage")
                if not isinstance(usage, dict) or not d.get("timestamp"):
                    continue
                if msg.get("model") in (None, "<synthetic>"):
                    continue
                try:
                    t = parse_time(d["timestamp"])
                except ValueError:
                    continue
                if t < since or (until is not None and t > until):
                    continue
                session = d.get("sessionId") or os.path.splitext(os.path.basename(path))[0]
                if sessions and session not in sessions:
                    continue
                mid = msg.get("id") or d.get("requestId") or d.get("uuid")
                cc = usage.get("cache_creation") or {}
                rec = {
                    "id": mid, "time": t, "session": session, "file": path,
                    "sidechain": bool(d.get("isSidechain")) or (os.sep + "subagents" + os.sep) in path,
                    "model": base_model(msg.get("model")),
                    "input_tokens": int(usage.get("input_tokens") or 0),
                    "cache_creation_input_tokens": int(usage.get("cache_creation_input_tokens") or 0),
                    "cache_read_input_tokens": int(usage.get("cache_read_input_tokens") or 0),
                    "output_tokens": int(usage.get("output_tokens") or 0),
                    "cache_write_1h": int(cc.get("ephemeral_1h_input_tokens") or 0),
                    "cache_write_5m": int(cc.get("ephemeral_5m_input_tokens") or 0),
                }
                # a transcript that does not say which kind of cache write it was: price as 5 minute
                known = rec["cache_write_1h"] + rec["cache_write_5m"]
                if known != rec["cache_creation_input_tokens"]:
                    rec["cache_write_5m"] += rec["cache_creation_input_tokens"] - known
                old = best.get(mid)
                if old is None or rec["output_tokens"] > old["output_tokens"]:
                    if old is not None:
                        rec["time"] = min(rec["time"], old["time"])
                    best[mid] = rec
    return list(best.values()), len(files)


def price(rec, prices):
    p = prices["models"].get(rec["model"])
    if p is None:
        return None
    lc = p.get("long_context")
    prompt = rec["input_tokens"] + rec["cache_creation_input_tokens"] + rec["cache_read_input_tokens"]
    if lc and prompt > lc["over_prompt_tokens"]:
        p = lc
    return (rec["input_tokens"] * p["input"] + rec["cache_write_5m"] * p["cache_write_5m"]
            + rec["cache_write_1h"] * p["cache_write_1h"] + rec["cache_read_input_tokens"] * p["cache_read"]
            + rec["output_tokens"] * p["output"]) / 1e6


def blank():
    d = {k: 0 for k in COUNTS}
    d.update(cache_write_5m_tokens=0, cache_write_1h_tokens=0, messages=0, cost_usd=0.0)
    return d


def add(bucket, rec, cost):
    for k in COUNTS:
        bucket[k] += rec[k]
    bucket["cache_write_5m_tokens"] += rec["cache_write_5m"]
    bucket["cache_write_1h_tokens"] += rec["cache_write_1h"]
    bucket["messages"] += 1
    bucket["cost_usd"] += cost or 0.0


def finish(bucket):
    bucket["tokens_total"] = sum(bucket[k] for k in COUNTS)
    bucket["cost_usd"] = round(bucket["cost_usd"], 6)
    return bucket


def unit(a):
    """The unit an attempt is charged to: "unit", or SC4D's "address"."""
    return a.get("unit", a.get("address"))


def load_attempts(path):
    out = []
    if not path or not os.path.isfile(path):
        return out
    for n, line in enumerate(open(path, encoding="utf-8"), 1):
        line = line.strip()
        if not line:
            continue
        try:
            a = json.loads(line)
            a["_start"] = parse_time(a["start"])
            a["_end"] = parse_time(a["end"]) if a.get("end") else None
            a["_line"] = n
            out.append(a)
        except (ValueError, KeyError) as e:
            print(f"score.py: attempts line {n} skipped: {e}", file=sys.stderr)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--since", required=True)
    ap.add_argument("--until")
    ap.add_argument("--prices", required=True)
    ap.add_argument("--attempts")
    ap.add_argument("--out", required=True)
    ap.add_argument("--projects-dir", default=os.path.expanduser("~/.claude/projects"))
    ap.add_argument("--session", action="append", default=[], help="only count these session ids (default: all)")
    args = ap.parse_args()

    since = parse_time(args.since)
    until = parse_time(args.until) if args.until else None
    prices = json.load(open(args.prices, encoding="utf-8"))
    messages, nfiles = read_messages(args.projects_dir, since, until, set(args.session))
    attempts = load_attempts(args.attempts)
    by_session = collections.defaultdict(list)
    timed = []
    for a in attempts:
        sess = a.get("session")
        if sess:
            for s in ([sess] if isinstance(sess, str) else sess):
                by_session[s].append(a)
        else:
            timed.append(a)

    def owners(rec):
        """The attempts a message is charged to (several when one worker handled a batch)."""
        if rec["session"] in by_session:
            cands = by_session[rec["session"]]
            inside = [a for a in cands if a["_start"] <= rec["time"] and (a["_end"] is None or rec["time"] <= a["_end"])]
            return inside or cands
        return [a for a in timed if a["_start"] <= rec["time"] and (a["_end"] is None or rec["time"] <= a["_end"])][:1]

    models, functions, overhead, total = {}, {}, blank(), blank()
    unpriced = collections.Counter()
    for rec in sorted(messages, key=lambda r: r["time"]):
        cost = price(rec, prices)
        if cost is None:
            unpriced[rec["model"]] += 1
        add(models.setdefault(rec["model"], blank()), rec, cost)
        add(total, rec, cost)
        own = owners(rec)
        if not own:
            add(overhead, rec, cost)
            continue
        # one message shared by the functions of a batch is split evenly between them
        addrs = sorted({unit(a) for a in own})
        share = dict(rec)
        for k in COUNTS + ("cache_write_5m", "cache_write_1h"):
            share[k] = rec[k] / len(addrs)
        for addr in addrs:
            f = functions.setdefault(addr, {"usage": blank(), "attempts": 0, "pass": False, "models": set()})
            add(f["usage"], share, (cost or 0.0) / len(addrs))
            f["models"].add(rec["model"])
    for a in attempts:
        f = functions.setdefault(unit(a), {"usage": blank(), "attempts": 0, "pass": False, "models": set()})
        f["attempts"] = max(f["attempts"], int(a.get("attempt") or 0))
        f["pass"] = f["pass"] or a.get("pass") in (True, "pass")
    for f in functions.values():
        u = f["usage"]
        for k in list(u):
            if isinstance(u[k], float) and k != "cost_usd":
                u[k] = round(u[k], 2)
        finish(u)
        f["models"] = sorted(f["models"])
    finish(overhead)
    finish(total)
    attributed = sum(f["usage"]["cost_usd"] for f in functions.values())
    out = {
        "since": since.isoformat(), "until": until.isoformat() if until else None,
        "generated": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "prices_source": prices.get("source"), "prices_retrieved": prices.get("retrieved"),
        "transcript_files_read": nfiles, "messages_counted": len(messages),
        "models": {m: finish(b) for m, b in sorted(models.items())},
        "total": total,
        "tokens_total": total["tokens_total"],
        "cost_usd": total["cost_usd"],
        "functions": dict(sorted(functions.items())),
        "attributed_cost_usd": round(attributed, 6),
        "overhead": overhead,
        "overhead_share_of_cost": round(overhead["cost_usd"] / total["cost_usd"], 4) if total["cost_usd"] else None,
        "unpriced_models": dict(unpriced),
    }
    with open(args.out, "w", encoding="utf-8") as fh:
        json.dump(out, fh, indent=1)
        fh.write("\n")
    print(f"score.py: {len(messages)} messages, {total['tokens_total']:,} tokens, ${total['cost_usd']:.4f} "
          f"(overhead ${overhead['cost_usd']:.4f}); wrote {args.out}")
    if unpriced:
        print(f"score.py: no price for {dict(unpriced)}", file=sys.stderr)


if __name__ == "__main__":
    main()
