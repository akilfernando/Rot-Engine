"""Compare frozen Engine::step candidates and retain every trial and its oracle."""
import argparse
from collections import defaultdict
import json
import os
from pathlib import Path
from runpy import run_path
from statistics import median
import subprocess
import time

HELPERS = run_path(str(Path(__file__).with_name("compare-release.py")),
                   run_name="comparison_helpers")
CORE, SIBLING = (HELPERS[key] for key in ("CORE", "SIBLING"))
hash_file, cpu, sibling_busy, percentile = (
    HELPERS[key] for key in ("digest", "cpu", "sibling_active", "percentile"))
ORACLE_FIELDS = ("digest", "final_tick", "final_commit_revision",
                 "attachments_per_object", "sampled_commit_count", "profiled_update_calls")
PER_CASE_METADATA = ("setup_ns", "reset_ns", "vm_bytes_after_reset",
                     "vm_bytes_after_warmup", "vm_bytes_after_samples", "vm_sampled_peak_bytes")


def orders(names, blocks):
    """Each candidate has an equal count at every ordinal position."""
    for block in range(blocks):
        for shift in range(len(names)):
            sequence = names[shift:] + names[:shift]
            yield sequence if block % 2 == 0 else list(reversed(sequence))


def run_candidate(config, flags, target):
    binary = config["binary"]
    environment = {key: value for key, value in os.environ.items()
                   if not key.startswith("ROT_QUALIFICATION_")}
    extra = config.get("env", {})
    assert all(key.startswith("ROT_QUALIFICATION_") for key in extra), tuple(extra)
    environment.update(extra)
    started = time.monotonic()
    before = cpu()
    try:
        process = subprocess.run(["taskset", "-c", str(CORE), binary,
                                  *flags, *config.get("flags", [])],
                                 env=environment, capture_output=True, text=True,
                                 timeout=480, check=False)
    except subprocess.TimeoutExpired as error:
        (target.with_suffix(".stderr")).write_bytes(error.stderr or b"")
        (target.with_suffix(".json")).write_bytes(error.stdout or b"")
        raise
    after = cpu()
    elapsed = time.monotonic() - started
    target.with_suffix(".json").write_text(process.stdout)
    target.with_suffix(".stderr").write_text(process.stderr)
    process.check_returncode()
    report = json.loads(process.stdout)
    assert all(report[field] == expected for field, expected in config.get("expect", {}).items()), report.keys()
    trials = {}
    for case in report["cases"]:
        key = f"{case['workload']}/{case['objects']}"
        assert key not in trials, key
        samples = case["sample_ns"]
        assert samples and len(samples) == report["measured_frames"], (key, len(samples))
        proof = {field:case[field] for field in ORACLE_FIELDS}
        for field in ("callback_oracle", "verified_callback_count", "independent_expected_digest"):
            if field in case:
                proof[field] = case[field]
        trials[key] = {"oracle": proof,
                       "ms": [percentile(samples, p) for p in (50, 95, 99, 100)],
                       **{field: case.get(field) for field in PER_CASE_METADATA}}
    condition = {"cpu_before":before, "cpu_after":after,
                 "sibling_busy":sibling_busy(before, after), "wall_seconds":elapsed,
                 "process_peak_rss_bytes":report.get("process_peak_rss_bytes")}
    return condition, trials


def compare(args):
    config = json.loads(args.config.read_text())
    assert args.blocks >= 2 and len(config) >= 2
    assert args.max_sibling_busy is None or 0 <= args.max_sibling_busy <= 1
    args.output.mkdir(parents=True, exist_ok=False)
    for name, candidate in config.items():
        assert name.isascii() and name.replace("-", "").isalnum(), name
        candidate["binary"] = str(Path(candidate["binary"]).resolve(strict=True))
        candidate["sha256"] = hash_file(Path(candidate["binary"]))
    flags = ["--qualification", "--warmup", str(args.warmup), "--frames", str(args.frames)]
    if args.objects:
        flags.extend(("--objects", str(args.objects)))
    if args.case:
        flags.extend(("--case", args.case))
    series = defaultdict(lambda: defaultdict(list))
    condition = []
    rejected = []
    oracle = None
    attempt_limit = 12 if args.max_sibling_busy is not None else 1
    for number, order in enumerate(orders(list(config), args.blocks), 1):
        for attempt in range(1, attempt_limit + 1):
            round_info = {"order": order, "candidates": {}, "attempt": attempt}
            round_results = {}
            for name in order:
                prefix = f"{number:02d}" if attempt_limit == 1 else f"{number:02d}-{attempt:02d}"
                path = args.output / f"{prefix}-{name}"
                record, trials = run_candidate(config[name], flags, path)
                compared = {key: case["oracle"] for key, case in trials.items()}
                if oracle is None:
                    oracle = compared
                assert compared == oracle, (number, name, oracle.keys() ^ compared.keys())
                round_results[name] = trials
                round_info["candidates"][name] = record
                print(prefix, name, f"{record['wall_seconds']:.2f}s",
                      f"SMT busy {record['sibling_busy']:.1%}", flush=True)
            quiet = args.max_sibling_busy
            if quiet is None or all(row["sibling_busy"] <= quiet
                                    for row in round_info["candidates"].values()):
                break
            rejected.append({"round": number, **round_info})
            (args.output / "rejected-rounds.json").write_text(json.dumps(rejected, indent=2)+"\n")
        else:
            raise RuntimeError(f"SMT sibling stayed busy for {attempt_limit} attempts at round {number}")
        for name, trials in round_results.items():
            for key, row in trials.items():
                series[key][name].append(row)
        condition.append(round_info)
    for candidate in config.values():
        assert candidate["sha256"] == hash_file(Path(candidate["binary"]))
    cases = {}
    reference = next(iter(config))
    for case, candidates in series.items():
        new = {}
        for name, rows in candidates.items():
            values = [row["ms"] for row in rows]
            baseline = [row["ms"] for row in candidates[reference]]
            new[name] = {
                "median_p50_p95_p99_max_ms": list(map(median,zip(*values))),
                "paired_p95_ratio": median(value[1] / base[1]
                                          for value,base in zip(values,baseline,strict=True)),
                "runs": rows,
            }
        cases[case] = new
    result = {"source":args.source,"flags":flags,"cpu":CORE,"sibling":SIBLING,
              "candidates":config,"conditions":condition,"oracle":oracle,"cases":cases,
              "max_sibling_busy":args.max_sibling_busy,"rejected_rounds":rejected}
    (args.output/"summary.json").write_text(json.dumps(result,indent=2)+"\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("config", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", required=True)
    parser.add_argument("--objects", type=int)
    parser.add_argument("--case")
    parser.add_argument("--blocks", type=int, default=4)
    parser.add_argument("--warmup", type=int, default=30)
    parser.add_argument("--frames", type=int, default=300)
    parser.add_argument("--max-sibling-busy", type=float)
    compare(parser.parse_args())
