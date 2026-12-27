"""Our layer over PolyStrata. Lives only in local/, so merging the original repository never conflicts.

  python local/local.py update            merge the original's newest code, then rebuild the engine if it changed
  python local/local.py build             compile strata-poly from this checkout
  python local/local.py config <src.json> make a run config for the built engine from the one setup wrote
  python local/local.py selftest
"""
import json
import os
import subprocess
import sys
from pathlib import Path

LOCAL = Path(__file__).resolve().parent
ROOT = LOCAL.parent
TERMINAL = ROOT / "terminal"
CUDA = Path(os.environ.get("CUDA_PATH") or r"E:\cuda13\toolkit")


def git(*args):
    subprocess.run(["git", "-C", str(ROOT), *args], check=True)


def tuned(args, overrides):
    """args with each "--flag value" of overrides replaced, or appended when absent."""
    out = list(args)
    for flag, value in overrides.items():
        if flag in out:
            out[out.index(flag) + 1] = value
        else:
            out += [flag, value]
    return out


def build():
    os.environ.update(CUDA_PATH=str(CUDA), STRATA_NVCC=str(CUDA / "bin" / "nvcc.exe"))
    sys.path.insert(0, str(TERMINAL))
    import setup  # the original's own build, so their build changes reach us unchanged

    gpu = subprocess.check_output(["nvidia-smi", "--query-gpu=compute_cap", "--format=csv,noheader"], text=True)
    arch = int(gpu.split()[0].replace(".", ""))
    setup.build_engine_poly({"arch": arch, "archs": [arch]}, True, None, "none")


def config(source):
    source = Path(source)
    cfg = json.loads(source.read_text(encoding="utf-8"))
    engine = TERMINAL / "engine-poly"
    meta = json.loads((engine / "BUILD.json").read_text(encoding="utf-8"))
    tune = json.loads((LOCAL / "tune.json").read_text(encoding="utf-8"))
    cfg["args"] = tuned(cfg["args"], tune.get(cfg.get("arch"), {}))
    cfg.update(exe=str(engine / "strata-poly.exe"), cwd=str(TERMINAL), lib_dirs=meta["cuda_dirs"],
               log=str(TERMINAL / (source.stem + ".log")))
    target = TERMINAL / source.name
    target.write_text(json.dumps(cfg, indent=1), encoding="utf-8")
    print(target)


def update():
    git("fetch", "origin")
    git("merge", "--no-edit", "origin/main")
    build()


def selftest():
    assert tuned(["--a", "1", "--b"], {"--a": "2", "--c": "3"}) == ["--a", "2", "--b", "--c", "3"]
    print("ok")


if __name__ == "__main__":
    commands = {"update": update, "build": build, "config": config, "selftest": selftest}
    if len(sys.argv) < 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    commands[sys.argv[1]](*sys.argv[2:])
