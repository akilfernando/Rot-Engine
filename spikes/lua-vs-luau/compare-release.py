"""Run immutable script-engine binaries on the same core in balanced order."""
import argparse
import hashlib
import itertools
import json
from pathlib import Path
import subprocess
from statistics import median
import time

CORE, SIBLING = 6, 7


def digest(path):
    with path.open("rb") as resource:
        return hashlib.file_digest(resource, "sha256").hexdigest()


def cpu():
    measured = {}
    selected = {f"cpu{core}" for core in (CORE, SIBLING)}
    for line in Path("/proc/stat").read_text().splitlines():
        name, *entries = line.split()
        if name in selected:
            ticks = tuple(map(int, entries[:8]))
            frequency = Path(f"/sys/devices/system/cpu/{name}/cpufreq/scaling_cur_freq")
            measured[name] = {"ticks":ticks,
                              "frequency_khz":int(frequency.read_text()) if frequency.exists() else None}
    assert set(measured) == selected, measured
    return measured


def sibling_active(before,after):
    old, new = [data[f"cpu{SIBLING}"]["ticks"] for data in (before,after)]
    delta = [end-begin for begin,end in zip(old,new)]
    assert sum(delta) > 0, delta
    return 1. - (delta[3] + delta[4])/sum(delta)


def percentile(samples, percent):
    values = sorted(samples)
    i = (len(values)-1)*percent/100
    lo,hi = int(i), min(int(i)+1,len(values)-1)
    return (values[lo] + (values[hi]-values[lo])*(i-lo))/1_000_000


def matched(args):
    args.output.mkdir(parents=True, exist_ok=True)
    names = ("lua54","luau","luau-native")[:len(args.binaries)]
    binaries = dict(zip(names,map(lambda p:p.resolve(strict=True),args.binaries),strict=True))
    hashes = {name:digest(binary) for name,binary in binaries.items()}
    assert len(set(hashes.values())) == len(binaries)
    all_orders = tuple(itertools.permutations(names))
    assert args.rounds >= len(all_orders) and args.rounds % len(all_orders) == 0
    trials = []
    reference = None
    count_keys=("operations","rust_to_lua_callbacks","snapshot_reads","staged_updates","commits",
                "frames_with_events","events","coroutines_created","coroutine_resumes",
                "modules_loaded_at_setup","gc_fixture_tables_created","digest")
    for run in range(args.rounds):
        trial = {}
        for name in all_orders[run % len(all_orders)]:
            before = cpu()
            started = time.monotonic()
            proc = subprocess.run(["taskset","-c",str(CORE),binaries[name]],
                                  capture_output=True,text=True,check=True,timeout=300)
            elapsed = time.monotonic()-started
            after = cpu()
            result = json.loads(proc.stdout)
            assert result["warmup_frames"] >= 30 and result["measured_frames"] >= 300, result.keys()
            assert result["native_requested"] == (name=="luau-native"), result["backend"]
            if name == "luau-native":
                assert result["native_supported"], result["backend"]
            cases = result["cases"]
            same_work = {(entry["workload"],entry["objects"]): tuple(entry[key] for key in count_keys)
                         for entry in cases}
            assert len(same_work) == 15, same_work
            if reference is None:
                reference = same_work
            assert reference == same_work, (run,name)
            assert all(len(case["sample_ns"]) == result["measured_frames"] for case in cases)
            active = sibling_active(before,after)
            (args.output/f"trial-{run+1}-{name}.json").write_text(proc.stdout)
            (args.output/f"trial-{run+1}-{name}.stderr.log").write_text(proc.stderr)
            trial[name] = {"cases":cases,"before":before,"after":after,
                           "sibling_active":active,"wall_seconds":elapsed,
                           "peak_rss_bytes":result.get("process_peak_rss_bytes")}
            print(f"Trial {run+1}/{args.rounds} {name} {elapsed:.1f} s, sibling busy {active:.1%}",flush=True)
        trials.append(trial)
    assert hashes == {name:digest(binary) for name,binary in binaries.items()}
    report = {}
    for workload,objects in reference:
        name_summary = {}
        for name in names:
            entries = [next(case for case in trial[name]["cases"]
                            if (case["workload"],case["objects"]) == (workload,objects))
                       for trial in trials]
            metrics = [[percentile(case["sample_ns"],pct) for pct in (50,95,99,100)]
                       for case in entries]
            name_summary[name] = {"p50_p95_p99_max_ms":list(map(median,zip(*metrics))),
                                  "per_trial_ms":metrics}
        baseline = name_summary["lua54"]["per_trial_ms"]
        for name in names[1:]:
            candidate = name_summary[name]["per_trial_ms"]
            name_summary[name]["paired_delta_ms"] = [
                median(new[i]-old[i] for old,new in zip(baseline,candidate,strict=True))
                for i in range(4)]
            name_summary[name]["paired_p95_ratio"] = median(
                new[1]/old[1] for old,new in zip(baseline,candidate,strict=True))
        report[f"{workload}/{objects}"] = name_summary
    no_frames = [{name:{key:value for key,value in row.items() if key != "cases"}
                  for name,row in trial.items()} for trial in trials]
    result={"p_core":CORE,"smt_sibling":SIBLING,
            "binaries":{name:str(path) for name,path in binaries.items()},
            "sha256":hashes, "commit":args.commit,"trials":no_frames,"workloads":report}
    (args.output/"summary.json").write_text(json.dumps(result,indent=2)+"\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--commit",required=True)
    parser.add_argument("--rounds",type=int,default=6)
    parser.add_argument("output",type=Path)
    parser.add_argument("binaries",nargs="+",type=Path)
    args=parser.parse_args()
    assert 2 <= len(args.binaries) <= 3
    matched(args)
