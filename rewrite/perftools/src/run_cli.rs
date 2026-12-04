//! The `perfrun` command line.

use std::io::Write;

use pipeline::cli::{self, Arg, Nargs, Outcome, Parsed, Spec, Type};

use crate::error::Result;
use crate::run::{repo_root, run, RunOptions};
use crate::sample::{baseline, sample, SampleOptions};

const DESCRIPTION: &str = "Runs a performance-test suite (perf/*.toml) unattended and reports on it (tools/perfreport.py).";
const MAIN_USAGE: &str = "usage: perfrun.py [-h] {run,sample,baseline} ...\n";

fn run_spec() -> Spec {
    let user_dir_help = Box::leak(format!("your OpenRCT2 folder (default: {})", parkdata::userdata::openrct2_dir().display()).into_boxed_str());
    let out_default = Box::leak(repo_root().join("build").join("perf").display().to_string().into_boxed_str());
    Spec::new("perfrun.py run", "")
        .positional("suite", Nargs::OneOrMore, "")
        .option(Arg::value(&["--exe"], "exe", "EXE").help("openrct2.exe of the patched build (engine \"default\")"))
        .option(Arg::append(&["--engine"], "engine", "NAME=PATH").help("another build, for cells with engine = NAME"))
        .option(Arg::value(&["--out"], "out", "OUT").default(out_default))
        .option(Arg::value(&["--user-dir"], "user_dir", "USER_DIR").help(user_dir_help))
        .option(Arg::append(&["--only"], "only", "ONLY").help("run only this cell (repeatable)"))
        .option(Arg::value(&["--seconds"], "seconds", "SECONDS").typed(Type::Int).help("seconds per cell (overrides the suite)"))
        .option(Arg::value(&["--repeats"], "repeats", "REPEATS").typed(Type::Int).help("repeats per cell (overrides the suite)"))
        .option(Arg::value(&["--baseline"], "baseline", "BASELINE").help("report.json to compare with (default perf/baselines/<suite>.json)"))
        .option(Arg::flag(&["--keep-sandboxes"], "keep_sandboxes").help("keep each cell's user folder (crashed cells always keep theirs)"))
        .option(Arg::flag(&["--dry-run"], "dry_run").help("make the sandboxes and print the commands, run nothing"))
}

fn sample_spec() -> Spec {
    let out_default = Box::leak(repo_root().join("perf").join("local").join("survey.toml").display().to_string().into_boxed_str());
    Spec::new("perfrun.py sample", "")
        .positional("source", Nargs::OneOrMore, "a folder of .park/.zip files, or a playlist")
        .option(Arg::value(&["--count"], "count", "COUNT").typed(Type::Int).default("20"))
        .option(Arg::value(&["--out"], "out", "OUT").default(out_default))
        .option(Arg::flag(&["--survey-views"], "survey_views").help("add the survey's [views]: overview and four still close-ups, 15 s each"))
        .option(Arg::flag(&["--scripts"], "scripts").help("run the parks' companion plugins"))
}

fn baseline_spec() -> Spec {
    Spec::new("perfrun.py baseline", "").positional("words", Nargs::OneOrMore, "the run folder, then the suite name")
}

fn main_failure(message: &str, err: &mut dyn Write) -> i32 {
    let _ = write!(err, "{MAIN_USAGE}perfrun.py: error: {message}\n");
    2
}

/// Reads a command line whose positional words must number `wanted`.
fn read<'a>(spec: &Spec, args: &[String], wanted: usize, out: &mut dyn Write, err: &mut dyn Write) -> std::result::Result<Parsed, i32> {
    let _ = &spec;
    match spec.parse(args) {
        Outcome::Run(p) if p.positionals().len() == wanted => Ok(p),
        Outcome::Run(p) => {
            let message = if p.positionals().len() < wanted {
                "the following arguments are required: suite".to_owned()
            } else {
                format!("unrecognized arguments: {}", p.positionals()[wanted..].join(" "))
            };
            Err(match spec.error(&message) {
                Outcome::Usage(text) => cli::finish(err, &text, 2),
                _ => 2,
            })
        }
        Outcome::Help(text) => Err(cli::finish(out, &text, 0)),
        Outcome::Usage(text) => Err(cli::finish(err, &text, 2)),
    }
}

/// Runs the command line; an `Err` is the tool giving up with a message.
pub fn main(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> Result<i32> {
    let Some((command, rest)) = args.split_first() else {
        return Ok(main_failure("the following arguments are required: command", err));
    };
    match command.as_str() {
        "-h" | "--help" => {
            let _ = write!(
                out,
                "{MAIN_USAGE}\n{DESCRIPTION}\n\npositional arguments:\n  {{run,sample,baseline}}\n    run                 run a suite\n    sample              write a playlist of parks spread over simulation size\n    baseline            keep a run's report as the suite's baseline\n\noptions:\n  -h, --help            show this help message and exit\n"
            );
            Ok(0)
        }
        "run" => {
            let p = match read(&run_spec(), rest, 1, out, err) {
                Ok(p) => p,
                Err(code) => return Ok(code),
            };
            let opts = RunOptions {
                suite: p.positionals()[0].clone(),
                exe: p.text("exe").map(str::to_owned),
                engines: p.list("engine").to_vec(),
                out: p.text("out").unwrap_or_default().to_owned(),
                user_dir: p.text("user_dir").map(str::to_owned),
                only: p.list("only").to_vec(),
                seconds: p.int("seconds"),
                repeats: p.int("repeats"),
                baseline: p.text("baseline").map(str::to_owned),
                keep_sandboxes: p.flag("keep_sandboxes"),
                dry_run: p.flag("dry_run"),
            };
            run(&opts, out, err)
        }
        "sample" => {
            let p = match read(&sample_spec(), rest, 1, out, err) {
                Ok(p) => p,
                Err(code) => return Ok(code),
            };
            sample(
                &SampleOptions {
                    source: p.positionals()[0].clone(),
                    count: p.int("count").unwrap_or(20),
                    out: p.text("out").unwrap_or_default().to_owned(),
                    survey_views: p.flag("survey_views"),
                    scripts: p.flag("scripts"),
                },
                out,
            )
        }
        "baseline" => {
            let p = match read(&baseline_spec(), rest, 2, out, err) {
                Ok(p) => p,
                Err(code) => return Ok(code),
            };
            baseline(&p.positionals()[0], &p.positionals()[1], out)
        }
        other => Ok(main_failure(&format!("argument command: invalid choice: '{other}' (choose from 'run', 'sample', 'baseline')"), err)),
    }
}
