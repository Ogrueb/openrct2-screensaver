#!/usr/bin/env python3
"""Starts one rewrite-pilot worker as a lean headless session and waits for it.

    python3 rewrite/tools/lean_rust.py <run id> <worker> --worktree DIR [--model claude-sonnet-5-5] [--system NAME] [--restart] [--dry-run]

From the SC4D rewrite-pilot handoff (docs in rewrite/README.md): one
`claude -p` process, run in the worker's own git worktree, with the shell as its only tool, no MCP
servers, settings or slash commands. Its system prompt is rewrite/runs/<run>/lean/system.md followed
by rewrite/runs/<run>/lean/<worker>.md (--system NAME uses lean/NAME.md in place of system.md). Its final reply, usage and session id go to
rewrite/runs/<run>/lean/<worker>.json in the main checkout; score it with
rewrite/tools/score.py --session <id>.
"""
import json, os, shutil, subprocess, sys, uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOKEN_VAR = "RCT_WORKER_OAUTH_TOKEN"
HOST_MARKERS = ("CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST", "CLAUDE_CODE_MCP_SERVE_CHILD", "CLAUDE_CODE_CHILD_SESSION")


def worker_env():
    """The child's environment. Cloud threads started from 4 December 2026 hold no sign-in a child can
    inherit, so the worker signs in with a long-lived token (`claude setup-token`) saved in the cloud
    environment as RCT_WORKER_OAUTH_TOKEN (a CLAUDE_CODE_ name is withheld from sessions): it becomes
    CLAUDE_CODE_OAUTH_TOKEN, and the host markers that tell the CLI to wait for the host's sign-in go.
    Without the variable (a signed-in CLI on a PC) the environment passes through unchanged."""
    env = dict(os.environ)
    token = env.pop(TOKEN_VAR, None)
    if token:
        env["CLAUDE_CODE_OAUTH_TOKEN"] = token
        for name in HOST_MARKERS:
            env.pop(name, None)
    return env


def main(argv):
    if len(argv) < 2 or argv[0].startswith("-") or "--worktree" not in argv:
        print(__doc__)
        return 2
    rid, worker = argv[0], argv[1]
    wt = Path(argv[argv.index("--worktree") + 1]).resolve()
    model = argv[argv.index("--model") + 1] if "--model" in argv else "claude-sonnet-5-5"
    lean = ROOT / "rewrite/runs" / rid / "lean"
    sysname = argv[argv.index("--system") + 1] if "--system" in argv else "system"
    system = (lean / f"{sysname}.md").read_text(encoding="utf-8") + "\n\n" + (lean / f"{worker}.md").read_text(encoding="utf-8")
    system = system.replace("<id>", rid).replace("<worker>", worker).replace("<worktree>", str(wt))
    sid = str(uuid.uuid4())
    cmd = [shutil.which("claude") or "claude", "-p", "--model", model, "--output-format", "json", "--session-id", sid,
           "--strict-mcp-config", "--setting-sources", "", "--disable-slash-commands",
           "--system-prompt", system, "--tools", "Bash", "--allowedTools", "Bash"]
    if "--dry-run" in argv:
        print("worker sign-in:", "token from " + TOKEN_VAR if os.environ.get(TOKEN_VAR) else "inherited environment")
        print(f"system prompt: {len(system)} characters, about {len(system) // 4} tokens; cwd {wt}")
        return 0
    prompt = f"Begin {rid} {worker}."
    if "--restart" in argv:
        prompt += (" Restart: your previous session was stopped. Your worktree keeps everything it committed"
                   " (git log, git status) and your attempts file; continue from there, commit as you go.")
        prev = lean / f"{worker}.json"
        if prev.exists():
            k = 1
            while (lean / f"{worker}-stopped{k}.json").exists():
                k += 1
            prev.rename(lean / f"{worker}-stopped{k}.json")
    (lean / f"{worker}.session").write_text(sid + "\n")
    r = subprocess.run(cmd, input=prompt, capture_output=True, text=True, encoding="utf-8", cwd=str(wt), env=worker_env())
    out = lean / f"{worker}.json"
    out.write_text(r.stdout if r.stdout.strip() else json.dumps({"exit": r.returncode, "stderr": r.stderr[-2000:]}))
    try:
        res = json.loads(r.stdout)
    except ValueError:
        print(f"worker failed (exit {r.returncode}): {(r.stderr or r.stdout)[-600:]}")
        return 1
    print("worker ended:", res.get("subtype"), "| turns:", res.get("num_turns"), "| cost reported:", res.get("total_cost_usd"))
    print((res.get("result") or "")[-2000:])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
