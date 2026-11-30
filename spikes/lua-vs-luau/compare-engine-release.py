"""Compare shipping and matched experimental controls through real Engine::step."""
import argparse
import itertools
import json
from pathlib import Path
from runpy import run_path
from statistics import median
import subprocess
import time

BASE = Path(__file__).resolve().parent
shared = run_path(str(BASE/"compare-release.py"), run_name="comparison_helpers")
cpu,digest,sibling_active,percentile = (shared[key] for key in
                                       ("cpu","digest","sibling_active","percentile"))
CORE=shared["CORE"]
EXPECTED = {
    "shipping": ("lua54",False,False),
    "generic": ("lua54",True,False),
    "watchdog": ("lua54",True,True),
    "luau": ("luau",True,True),
    "luau-native": ("luau_native",True,True),
}


OPTIMIZED = {
    "shipping": ("lua54","shipping",False),
    "shipping-watchdog": ("lua54","shipping",True),
    "lua-fast": ("lua54","fast",True),
    "luau-fast": ("luau","fast",True),
    "luau-native-fast": ("luau_native","fast",True),
}


def sequences(names):
    # A Williams balanced round for four variants. Repeat in reverse order.
    if len(names) == 4:
        first = (0,1,3,2)
        orders = [tuple(names[(i+j)%4] for i in first) for j in range(4)]
        return orders+list(reversed(orders))
    # Five variants balance ordinal position and adjacency with reverse orders.
    first = (0,1,4,2,3)
    orders = [tuple(names[(i+j)%5] for i in first) for j in range(5)]
    return [order for row in orders for order in (row,tuple(reversed(row)))]


def run(args):
    root=args.output
    root.mkdir(parents=True,exist_ok=True)
    expected = OPTIMIZED if args.optimized else EXPECTED
    fields = ("backend","pose_accessor","watchdog_hooks") if args.optimized else (
        "backend","generic_pose","watchdog_hooks")
    names=tuple(expected)[:len(args.binaries)]
    binaries=dict(zip(names,(p.resolve(strict=True) for p in args.binaries),strict=True))
    hashes={k:digest(v) for k,v in binaries.items()}
    assert len(set(hashes.values()))==len(binaries)
    rounds=sequences(names)
    if args.single_balance:
        rounds=rounds[:4] if len(names)==4 else rounds[::2]
    reference=None
    trial_metadata=[]
    data={key:{} for key in names}
    keys=("attachments_per_object","sampled_commit_count","profiled_update_calls","final_tick",
          "final_commit_revision","digest")
    for index,order in enumerate(rounds,1):
        metadata={}
        for label in order:
            before=cpu()
            start=time.monotonic()
            command = ["taskset","-c",str(CORE),binaries[label]]
            if args.objects is not None:
                command.extend(("--objects",str(args.objects)))
            process=subprocess.run(command,capture_output=True,text=True,check=True,timeout=360)
            duration=time.monotonic()-start
            after=cpu()
            row=json.loads(process.stdout)
            assert tuple(row[k] for k in fields)==expected[label], (label,row["backend"])
            assert row["watchdog_armed"] is False
            if label in ("luau-native","luau-native-fast"):
                assert row.get("native_requested") is True
            assert row["measured_frames"]>=300 and row["warmup_frames"]>=30
            items={(c["workload"],c["objects"]):c for c in row["cases"]}
            assert len(items)==(5 if args.objects else 15)
            normalized={key:tuple(case[k] for k in keys) for key,case in items.items()}
            assert all(len(case["sample_ns"])==row["measured_frames"] for case in items.values())
            if reference is None:
                reference=normalized
            assert normalized==reference, (label,index)
            for key,case in items.items():
                data[label].setdefault(key,[]).append({
                    "p50_p95_p99_max_ms":[percentile(case["sample_ns"],p) for p in (50,95,99,100)],
                    "reset_ms":case["reset_ns"]/1e6,"vm_sampled_peak_bytes":case["vm_sampled_peak_bytes"],
                })
            record={"before":before,"after":after,"seconds":duration,
                    "sibling_busy":sibling_active(before,after),
                    "peak_rss_bytes":row.get("process_peak_rss_bytes")}
            metadata[label]=record
            (root/f"{index:02d}-{label}.json").write_text(process.stdout)
            (root/f"{index:02d}-{label}.stderr.log").write_text(process.stderr)
            print(f"{index}/{len(rounds)} {label}: {duration:.1f} s, sibling busy {record['sibling_busy']:.1%}",
                  flush=True)
        trial_metadata.append(metadata)
    assert hashes=={key:digest(val) for key,val in binaries.items()}
    cases={}
    for case,proof in reference.items():
        workload,count=case
        result={}
        for label in names:
            samples=data[label][case]
            groups=[s["p50_p95_p99_max_ms"] for s in samples]
            result[label]={
                "p50_p95_p99_max_ms":list(map(median,zip(*groups))),
                "reset_ms":median(s["reset_ms"] for s in samples),
                "vm_sampled_peak_bytes":median(s["vm_sampled_peak_bytes"] for s in samples),
                "per_trial_ms":groups,
            }
        pairs=list(zip(names,names[1:]))
        result["matched_p95_ratios"]={f"{a}_to_{b}":median(
            new[1]/old[1] for old,new in
            zip(result[a]["per_trial_ms"],result[b]["per_trial_ms"],strict=True)) for a,b in pairs}
        result["oracle"] = dict(zip(keys,proof,strict=True))
        cases[f"{workload}/{count}"]=result
    report={"source_commit":args.commit,"objects":args.objects,"optimized":args.optimized,"binaries":{k:str(v) for k,v in binaries.items()},
            "sha256":hashes,"trial_metadata":trial_metadata,"cases":cases}
    (root/"summary.json").write_text(json.dumps(report,indent=2)+"\n")


parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument("--commit",required=True)
parser.add_argument("--optimized",action="store_true")
parser.add_argument("--single-balance",action="store_true")
parser.add_argument("--objects",type=int)
parser.add_argument("output",type=Path)
parser.add_argument("binaries",nargs="+",type=Path)
args=parser.parse_args()
assert 4<=len(args.binaries)<=5
run(args)
