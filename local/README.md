# local: our layer over PolyStrata

Everything of ours is in this folder, so `git merge origin/main` never conflicts.

| File | What it is |
|---|---|
| `local.py` | update from the original, build the engine, make a run config |
| `tune.json` | engine flags measured on a 12 GB card with 32 GB RAM, by model arch |
| `bottleneck.py` | watches the engine log and says what a request waited on |
| `launcher/` | Windows app (Rust, egui): start a model, live monitor, chat with web search, IDE setup |

Run with the Python of a PolyStrata install (`terminal/.venv`). The build needs Visual Studio 2022 C++ tools and
the CUDA 13.0 toolkit (`CUDA_PATH`, default `E:\cuda13\toolkit`).

```
python local/local.py update
python local/local.py config <config setup wrote>
```

## Launcher

```
cd local/launcher
cargo build --release
```

Run `local/launcher/target/release/polystrata-launcher.exe`. It lists `terminal/strata-*.json`; closing it, or a crash, ends
the model and engine it started. A TinyFish API key (Settings tab, kept in `%APPDATA%\PolyStrata`) switches web search to
TinyFish. `cargo test --release -- --include-ignored` also starts the model for real and searches the web.

## Basalt у лончері

Лончер також запускає [Basalt](https://github.com/jesdga95/basalt): покладіть у `terminal/` файл `basalt-<назва>.json`
(з вашими шляхами, у git його не додавайте):

```json
{
  "model_name": "my-model",
  "display_name": "Basalt · My model",
  "basalt_exe": "C:\\path\\to\\basalt\\bin\\basalt.exe",
  "pack": "C:\\path\\to\\model.basalt",
  "args": ["--kv", "int8", "--max-context", "131072", "--adapt-decay", "0.98", "--adapt-swaps", "32"],
  "port": 8080
}
```
