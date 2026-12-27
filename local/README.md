# local: our layer over PolyStrata

Everything of ours is in this folder, so `git merge origin/main` never conflicts.

| File | What it is |
|---|---|
| `local.py` | update from the original, build the engine, make a run config |
| `tune.json` | engine flags measured on a 12 GB card with 32 GB RAM, by model arch |
| `bottleneck.py` | watches the engine log and says what a request waited on |

Run with the Python of a PolyStrata install (`terminal/.venv`). The build needs Visual Studio 2022 C++ tools and
the CUDA 13.0 toolkit (`CUDA_PATH`, default `E:\cuda13\toolkit`).

```
python local/local.py update
python local/local.py config <config setup wrote>
```
