"""Watch a running PolyStrata model and say, per request, what limited it.

Run with PolyStrata's Python:  terminal\\.venv\\Scripts\\python.exe bottleneck.py  [log file]
Reads only: the engine log, nvidia-smi, RAM, CPU and disk counters. Appends bottleneck-csv.log beside the watched log.
"""
import csv, glob, os, re, subprocess, sys, time

LINE = re.compile(r"prompt (\d+) tokens = (\d+) reused \+ (\d+) read in (\d+) ms .*?"
                  r"(\d+) generated in (\d+) ms \(([\d.]+) tok/s\)")


def verdict(r):
    out = []
    if r["reused"] == 0 and r["read"] > 4000:
        out.append(f"весь промпт прочитано заново ({r['read_s']:.0f} с): кеш розмови не спрацював")
    elif r["read_s"] > 2 * r["gen_s"] and r["read_s"] > 3:
        out.append("час іде на читання промпту: менше контексту в клієнті")
    if r["ram_free_gb"] < 4:
        out.append("мало RAM: закрийте програми")
    # 1 s samples: a short request's disk average is mostly noise
    if r["disk_mb_s"] > 100 and r["read_s"] + r["gen_s"] > 3:
        out.append("читання з диска: експерти/PLE не тримаються в RAM")
    if r["vram_free_mb"] < 300:
        out.append("VRAM впритул: закрийте GPU-програми (браузер, Discord)")
    if r["gpu_pct"] < 50 and r["cpu_pct"] > 60:
        out.append("GPU чекає на CPU: експерти поза VRAM")
    return "; ".join(out) or "вузького місця не видно"


def parse(line):
    m = LINE.search(line)
    if not m:
        return None
    total, reused, read, read_ms, gen, gen_ms, tps = m.groups()
    return dict(total=int(total), reused=int(reused), read=int(read), read_s=int(read_ms) / 1000,
                gen=int(gen), gen_s=int(gen_ms) / 1000, tok_s=float(tps))


def selftest():
    r = parse("strata serve: prompt 36838 tokens = 0 reused + 36838 read in 22664 ms (1625.4 tok/s), "
              "552 generated in 9259 ms (59.6 tok/s), drafts accepted 123 of 274")
    assert r["read"] == 36838 and r["tok_s"] == 59.6
    r.update(ram_free_gb=10, disk_mb_s=0, vram_free_mb=900, gpu_pct=90, cpu_pct=20)
    assert "заново" in verdict(r)
    r.update(reused=36000, read=80, read_s=0.3)
    assert verdict(r) == "вузького місця не видно"
    assert parse("strata-poly: ready for requests") is None
    print("ok")


def sample(psutil, last_disk):
    gpu, vram = subprocess.check_output(
        ["nvidia-smi", "--query-gpu=utilization.gpu,memory.free", "--format=csv,noheader,nounits", "-i", "0"],
        text=True).split(",")
    disk = psutil.disk_io_counters().read_bytes
    return (int(gpu), int(vram), psutil.virtual_memory().available / 2**30, psutil.cpu_percent(),
            (disk - last_disk) / 2**20), disk


def main():
    import psutil
    logs = sys.argv[1:] or sorted(glob.glob(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "terminal", "strata-*.log")), key=os.path.getmtime)[-1:]
    if not logs:
        sys.exit("Лог не знайдено: спершу запустіть модель.")
    out = os.path.join(os.path.dirname(os.path.abspath(logs[0])), "bottleneck-csv.log")
    new = not os.path.exists(out)
    samples, disk, writer = [], psutil.disk_io_counters().read_bytes, None
    with open(logs[0], encoding="utf-8", errors="replace") as log, \
         open(out, "a", newline="", encoding="utf-8-sig") as f:
        log.seek(0, os.SEEK_END)
        print(f"Стежу за {logs[0]}\nНадсилайте запити з Kilo Code. Ctrl+C - вихід.", flush=True)
        while True:
            time.sleep(1)
            s, disk = sample(psutil, disk)
            samples = samples[-599:] + [s]
            for line in log.readlines():
                r = parse(line)
                if not r:
                    continue
                # only the seconds this request ran, not the idle time before it
                busy = samples[-max(1, round(r["read_s"] + r["gen_s"])):]
                gpu, vram, ram, cpu, read_mb = zip(*busy)
                r.update(gpu_pct=round(sum(gpu) / len(busy)), vram_free_mb=min(vram),
                         ram_free_gb=round(min(ram), 1), cpu_pct=round(sum(cpu) / len(busy)),
                         disk_mb_s=round(sum(read_mb) / len(busy)))
                r["verdict"] = verdict(r)
                if writer is None:
                    writer = csv.DictWriter(f, fieldnames=["time", *r])
                    if new:
                        writer.writeheader()
                writer.writerow({"time": time.strftime("%F %T"), **r})
                f.flush()
                print(f"\n{time.strftime('%T')}  промпт {r['total']} (з кешу {r['reused']}), читання {r['read_s']:.1f} с, "
                      f"відповідь {r['gen']} ток. за {r['gen_s']:.1f} с = {r['tok_s']} ток/с\n"
                      f"  GPU {r['gpu_pct']}%  VRAM вільно {r['vram_free_mb']} МБ  RAM вільно {r['ram_free_gb']} ГБ  "
                      f"CPU {r['cpu_pct']}%  диск {r['disk_mb_s']} МБ/с\n  -> {r['verdict']}", flush=True)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1:] == ["--selftest"]:
        selftest()
    else:
        try:
            main()
        except KeyboardInterrupt:
            pass
