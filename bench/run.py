#!/usr/bin/env python3
"""Compares bruno-rs with Bruno: how long they take and how much memory they need. Linux only.

    bench/run.py cli     the command line programs
    bench/run.py files   the code that reads and writes request files
    bench/run.py app     the desktop apps, in a virtual screen (needs Xvfb and xdotool)

Run them one after another, on a machine that does nothing else. Each prints tables in Markdown and
writes all single values to target/bench/<name>.json.

Before: tools/fetch-original.sh, cargo build --release, and for `files` also
cargo build --release -p bruno-core --example read-files. `app` needs the pages of Bruno's app too,
see docs/BENCHMARKS.md. BRUNO is the folder of the original (default: reference/bruno).
PUBLISHED can be the folder of an installed npm package @usebruno/cli, to measure that as well.
"""

import json
import mmap
import os
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BRUNO = Path(os.environ.get("BRUNO", ROOT / "reference/bruno")).resolve()
OUT = ROOT / "target/bench"


def environment(home, **more):
    """No proxies and no settings of the user."""
    home.mkdir(parents=True, exist_ok=True)
    return {"PATH": os.environ["PATH"], "HOME": str(home), "LANG": "C.UTF-8", **more}


# --- Collections -----------------------------------------------------------------------------------

def request(number, url, method="get", more="", body="none"):
    return (f"meta {{\n  name: request {number}\n  type: http\n  seq: {number}\n}}\n\n"
            f"{method} {{\n  url: {url}\n  body: {body}\n  auth: none\n}}\n{more}")


def full(number, url):
    """A body with a variable, an assertion, a script and a test."""
    return request(number, url + "/users/{{number}}?page=1", "post", f"""
headers {{
  X-Number: {{{{number}}}}
}}

body:json {{
  {{"number": {number}, "name": "{{{{name}}}}"}}
}}

vars:pre-request {{
  name: Ada
}}

assert {{
  res.status: eq 200
}}

script:pre-request {{
  bru.setVar("number", {number});
}}

tests {{
  test("has a name", function () {{
    expect(res.body.name).to.equal("Ada");
  }});
}}
""", "json")


def computing(number, url):
    """A script that has something to do: hashes, sorting and text."""
    return request(number, url, more="""
script:pre-request {
  const CryptoJS = require('crypto-js');
  let hash = 'start';
  for (let i = 0; i < 300; i++) hash = CryptoJS.SHA256(hash + i).toString();
  const rows = Array.from({ length: 20000 }, (_, i) => ({ id: (i * 7919) % 20011, name: 'row ' + i }));
  rows.sort((a, b) => a.id - b.id);
  const text = JSON.stringify(rows.filter((row) => row.id % 3 === 0).map((row) => row.name.toUpperCase()));
  bru.setVar('result', hash + JSON.parse(text).length);
}
""")


def collection(folder, count, make, per_folder=None):
    folder.mkdir(parents=True)
    (folder / "bruno.json").write_text(json.dumps({"version": "1", "name": folder.name, "type": "collection"}))
    for i in range(1, count + 1):
        place = folder
        if per_folder:
            group = (i - 1) // per_folder + 1
            place = folder / f"group {group:03}"
            if not place.exists():
                place.mkdir()
                (place / "folder.bru").write_text(f"meta {{\n  name: group {group:03}\n  seq: {group}\n}}\n")
        (place / f"request {i:04}.bru").write_text(make(i))
    return folder


# --- One program at a time ---------------------------------------------------------------------------

def run(command, folder, env, errors=None):
    """Wall time and processor time in seconds, and what was printed."""
    with tempfile.TemporaryFile() as out:
        start = time.perf_counter()
        child = subprocess.Popen(command, cwd=folder, env=env, stdin=subprocess.DEVNULL, stdout=out,
                                 stderr=errors or out)
        _, status, usage = os.wait4(child.pid, 0)
        wall = time.perf_counter() - start
        child.returncode = os.waitstatus_to_exitcode(status)
        out.seek(0)
        text = out.read().decode()
    if child.returncode:
        sys.exit(f"{command} ended with {child.returncode}:\n{text[-3000:]}")
    return wall, usage.ru_utime + usage.ru_stime, text


def peak(command, folder, env):
    """The most memory a program ever had, in MB. Looked up very often, so not while timing."""
    child = subprocess.Popen(command, cwd=folder, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL)
    most = 0
    own = os.readlink("/proc/self/exe")
    while child.poll() is None:
        try:
            # Before it becomes the program, a child is a copy of this one.
            if os.readlink(f"/proc/{child.pid}/exe") != own:
                status = Path(f"/proc/{child.pid}/status").read_text()
                most = max(most, int(re.search(r"VmHWM:\s+(\d+)", status)[1]))
        except (OSError, TypeError):
            pass
        time.sleep(0.0005)
    return most / 1024


def table(head, rows):
    print("| " + " | ".join(head) + " |\n| " + " | ".join(["---"] * len(head)) + " |")
    for row in rows:
        print("| " + " | ".join(row) + " |")
    print(flush=True)


def seconds(values):
    unit, factor = ("ms", 1000) if statistics.median(values) < 1 else ("s", 1)
    show = (lambda v: f"{v * factor:.0f}" if v * factor >= 100 else f"{v * factor:.1f}") if unit == "ms" else (lambda v: f"{v:.2f}")
    return f"{show(statistics.median(values))} {unit} ({show(min(values))}–{show(max(values))})"


def ratio(slow, fast):
    value = statistics.median(slow) / statistics.median(fast)
    return f"{value:.0f}×" if value >= 10 else f"{value:.1f}×"


def save(name, data):
    OUT.mkdir(parents=True, exist_ok=True)
    data = {"load before": LOAD, "processors": os.cpu_count(), **data}
    (OUT / f"{name}.json").write_text(json.dumps(data, indent=1))


# --- The command line --------------------------------------------------------------------------------

def cli(work):
    programs = {"bruno-rs": [str(ROOT / "target/release/bru")],
                "Bruno": ["node", str(BRUNO / "packages/bruno-cli/bin/bru.js")]}
    if "PUBLISHED" in os.environ:
        programs["published"] = ["node", str(Path(os.environ["PUBLISHED"]).resolve() / "bin/bru.js")]
    server = subprocess.Popen(["node", str(ROOT / "bench/server.mjs")], stdout=subprocess.PIPE, text=True)
    try:
        url = server.stdout.readline().strip()
        env = environment(work / "home")
        # What it is, a collection, how many requests, and how often to run it.
        cases = [
            ("Start and print the version", None, 0, 15),
            ("1 request", collection(work / "one", 1, lambda i: request(i, url)), 1, 15),
            ("100 requests", collection(work / "plain", 100, lambda i: request(i, url)), 100, 9),
            ("1000 requests in 100 folders", collection(work / "many", 1000, lambda i: request(i, url), 10), 1000, 5),
            ("50 requests with a body, variables, an assertion, a script and a test",
             collection(work / "full", 50, lambda i: full(i, url)), 50, 5),
            ("5 requests with scripts that compute", collection(work / "computing", 5, lambda i: computing(i, url)), 5, 5),
            ("1 request, answered with 20 MB of JSON",
             collection(work / "big", 1, lambda i: request(i, url + "/big?mb=20")), 1, 9),
        ]
        results = {}
        for name, folder, count, times in cases:
            arguments = ["run", "-r"] if folder else ["--version"]
            result = {program: {"wall": [], "cpu": [], "peak": []} for program in programs}
            # They take turns, so that a slow moment of the machine hits all of them. The first turn warms up.
            for turn in range(times + 1):
                for program, command in programs.items():
                    wall, cpu, text = run(command + arguments, folder or work, env)
                    found = re.search(r"│ Requests +│ +(\d+) \((\d+) Passed\)", text)
                    if folder and (not found or [int(n) for n in found.groups()] != [count, count]):
                        sys.exit(f"{program} did not pass all requests of `{name}`:\n{text[-3000:]}")
                    if turn:
                        result[program]["wall"].append(wall)
                        result[program]["cpu"].append(cpu)
            for program, command in programs.items():
                result[program]["peak"] = [peak(command + arguments, folder or work, env) for _ in range(3)]
            results[name] = result
            print(f"{name}: done", file=sys.stderr, flush=True)
    finally:
        server.kill()
    save("cli", {"results": results})
    others = [p for p in programs if p != "bruno-rs"]
    for title, key, show in [("Time", "wall", seconds), ("Processor time", "cpu", seconds),
                             ("Peak memory", "peak", lambda v: f"{statistics.median(v):.0f} MB")]:
        rows = [[name] + [show(r[p][key]) for p in programs] + [ratio(r[p][key], r["bruno-rs"][key]) for p in others]
                for name, r in results.items()]
        table([title, *programs, *(f"{p} / bruno-rs" for p in others)], rows)


# --- Files ------------------------------------------------------------------------------------------

def files(work):
    listed = subprocess.run(["git", "ls-files", "-z"], cwd=BRUNO, capture_output=True, text=True, check=True).stdout
    names = []
    for name in listed.split("\0"):
        path = BRUNO / name
        if path.suffix not in (".bru", ".yml") or "environments" in path.parts:
            continue
        if path.stem in ("folder", "collection", "opencollection", "workspace"):
            continue
        text = path.read_text(errors="replace")
        # What is not a request, or a test for broken files, is left out.
        is_request = r"\Ameta \{[^}]*type: (http|graphql)\n" if path.suffix == ".bru" else r"\Ainfo:\n(  .*\n)*  type: (http|graphql)\n"
        if re.search(is_request, text):
            names.append(str(path))
    (work / "names").write_text("\n".join(names))
    commands = {"bruno-rs": [str(ROOT / "target/release/examples/read-files"), str(work / "names"), "2"],
                "Bruno": ["node", str(ROOT / "bench/read-files.mjs"), str(BRUNO), str(work / "names"), "2"]}
    env = environment(work / "home")
    turns = {program: [] for program in commands}
    for _ in range(3):
        for program, command in commands.items():
            turns[program].append(json.loads(run(command, work, env, subprocess.DEVNULL)[2]))
    save("files", {"results": turns})
    rows = []
    for form in ["bru", "yml"]:
        rust, bruno = [[turn[form] for turn in turns[p]] for p in commands]
        for key in ["files", "broken", "bytes", "written"]:
            if rust[0][key] != bruno[0][key]:
                sys.exit(f"The two do not agree about {form} files, {key}: {rust[0][key]} and {bruno[0][key]}")
        for work_name in ["read", "write"]:
            speed = lambda all: [turn["files"] / turn[work_name] * 1000 for turn in all]
            a, b = speed(rust), speed(bruno)
            what = f"{work_name.capitalize()} {rust[0]['files']} `.{form}` files ({rust[0]['bytes'] / 1000:.0f} kB)"
            rows.append([what, *(f"{statistics.median(v):,.0f} files/s" for v in (a, b)), ratio(a, b)])
    table(["", *commands, "bruno-rs / Bruno"], rows)


# --- The desktop app ----------------------------------------------------------------------------------

WIDTH, HEIGHT = 1280, 800


class Screen:
    """A virtual screen whose pixels are in a file."""

    def __init__(self, folder):
        folder.mkdir()
        out, into = os.pipe()
        self.server = subprocess.Popen(["Xvfb", "-displayfd", str(into), "-screen", "0", f"{WIDTH}x{HEIGHT}x24", "-fbdir",
                                        str(folder), "-nocursor"], stderr=subprocess.DEVNULL, pass_fds=[into])
        os.close(into)
        # It says which number was free once it is ready.
        with open(out) as number:
            self.display = f":{number.readline().strip()}"
        if self.display == ":":
            sys.exit("Xvfb did not start")
        self.file = folder / "Xvfb_screen0"
        with open(self.file, "rb") as file:
            self.pixels = mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ)

    def look(self):
        return self.pixels[-WIDTH * HEIGHT * 4:]

    def settle(self, before, start, app, log):
        """Waits until nothing has moved for two seconds. Gives back when the first and the last thing moved."""
        first = last = None
        while True:
            now = time.perf_counter() - start
            pixels = self.look()
            if pixels != before:
                line = WIDTH * 4
                moved = sum(pixels[i:i + line] != before[i:i + line] for i in range(0, len(pixels), line))
                before = pixels
                # A thin line that changes its shade seconds later is nothing that people wait for.
                if moved > 2:
                    first, last = first or now, now
            if last and now - last > 2:
                return first, last
            if now > 60 or app.poll() is not None:
                sys.exit(f"{app.args[0]} showed nothing new, see {log}")
            time.sleep(0.004)


def family(root):
    """A process and everything it started."""
    parents = {}
    for entry in Path("/proc").iterdir():
        if entry.name.isdigit():
            try:
                parents[int(entry.name)] = int((entry / "stat").read_text().rsplit(")", 1)[1].split()[1])
            except OSError:
                pass
    found = [root]
    for pid in found:
        found += [child for child, parent in parents.items() if parent == pid]
    return found


def memory(pids):
    """In MB. What processes share counts once."""
    total = 0
    for pid in pids:
        try:
            total += int(re.search(r"^Pss:\s+(\d+)", Path(f"/proc/{pid}/smaps_rollup").read_text(), re.M)[1])
        except (OSError, TypeError):
            pass
    return total / 1024


def used(pids):
    """Processor time in seconds."""
    ticks = 0
    for pid in pids:
        try:
            ticks += sum(int(n) for n in Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[11:13])
        except OSError:
            pass
    return ticks / os.sysconf("SC_CLK_TCK")


def watch(screen, command, env, folder, picture, click):
    """Starts an app, clicks at a place if there is one, and looks at the screen all the time."""
    before = screen.look()
    log = folder / "log"
    with open(log, "w") as out:
        start = time.perf_counter()
        app = subprocess.Popen(command, cwd=folder, env=env, stdout=out, stderr=out, start_new_session=True)
        first, ready = screen.settle(before, start, app, log)
        opened = 0
        if click:
            subprocess.run(["xdotool", "mousemove", *click], env=env, check=True)
            time.sleep(0.5)
            before, start = screen.look(), time.perf_counter()
            subprocess.run(["xdotool", "click", "1"], env=env, check=True)
            _, opened = screen.settle(before, start, app, log)
        pids = family(app.pid)
        busy = used(pids)
        time.sleep(3)
        result = {"first": first, "ready": ready, "open": opened, "all": ready + opened, "memory": memory(pids),
                  "cpu": busy, "idle": (used(pids) - busy) / 3 * 100, "processes": len(pids)}
        shutil.copyfile(screen.file, picture)
        app.terminate()
        try:
            app.wait(10)
        except subprocess.TimeoutExpired:
            os.killpg(app.pid, signal.SIGKILL)
            app.wait()
    while any(Path(f"/proc/{pid}").exists() for pid in pids):
        time.sleep(0.05)
    time.sleep(0.5)
    return result


def bruno_profile(home, folder):
    """The settings that Bruno has after somebody added this collection and closed the welcome page."""
    config = home / ".config/bruno"
    space = config / "default-workspace"
    space.mkdir(parents=True, exist_ok=True)
    version = json.loads((BRUNO / "packages/bruno-electron/package.json").read_text())["version"]
    (space / "workspace.yml").write_text(
        'opencollection: 1.0.0\ninfo:\n  name: "My Workspace"\n  type: workspace\n\ncollections:\n'
        f'  - name: "{folder.name}"\n    path: "{folder}"\n\nspecs:\n\ndocs: \'\'\n')
    (config / "preferences.json").write_text(json.dumps({
        "window-bounds": {"x": 0, "y": 0, "width": WIDTH, "height": HEIGHT},
        "preferences": {
            "onboarding": {"hasLaunchedBefore": True, "hasSeenWelcomeModal": True, "lastSeenVersion": version},
            "general": {"defaultLocation": str(home / "bruno"), "defaultWorkspacePath": str(space)}}}))
    (config / "ui-state-snapshot.json").write_text(json.dumps({
        "version": "0.0.1", "activeWorkspacePath": str(space),
        "extras": {"devTools": {"open": False}, "sidebar": {"collapsed": False, "width": 250}},
        "workspaces": [{"pathname": str(space), "environment": "", "lastActiveCollectionPathname": None,
                        "activeWorkspaceTabType": "workspaceOverview", "sorting": "default",
                        "workspaceTabs": ["workspaceOverview"], "collections": [str(folder)]}],
        "collections": [{"pathname": str(folder), "workspacePathname": str(space),
                         "environment": {"collection": "", "global": ""}, "environmentPath": "",
                         "selectedEnvironment": "", "isOpen": False, "isMounted": False, "activeTab": None, "tabs": []}]}))


def app(work):
    OUT.mkdir(parents=True, exist_ok=True)
    electron = BRUNO / "node_modules/electron/dist/electron"
    screen = Screen(work / "screen")
    results = {}
    try:
        for count in [10, 1000]:
            folder = collection(work / f"{count} requests", count, lambda i: request(i, "http://localhost"), 10)
            bruno, rust = work / f"bruno-{count}", work / f"rust-{count}"
            rust.mkdir()
            programs = {
                # It reads a collection when it starts. Bruno only does that when somebody clicks on its name.
                "bruno-rs": (rust, None, [str(ROOT / "target/release/bruno-rs"), "--settings", str(rust / "settings"),
                                          str(folder)], {}),
                "Bruno": (bruno, ("50", "86"), [str(electron), "--no-sandbox", str(BRUNO / "packages/bruno-electron")],
                          {"ELECTRON_IS_DEV": "0", "DISABLE_SAMPLE_COLLECTION_IMPORT": "true"}),
            }
            turns = {program: [] for program in programs}
            for turn in range(6):
                # The caches stay, but what was open is forgotten.
                bruno_profile(bruno, folder)
                for program, (home, click, command, more) in programs.items():
                    picture = OUT / f"{program}-{count}.xwd"
                    result = watch(screen, command, environment(home, DISPLAY=screen.display, **more), home, picture, click)
                    if turn:
                        turns[program].append(result)
                    print(count, program, {k: round(v, 2) for k, v in result.items()}, file=sys.stderr, flush=True)
            results[f"{count} requests"] = turns
    finally:
        screen.server.kill()
    save("app", {"results": results})
    rows = []
    for name, turns in results.items():
        for title, key, show in [
            ("First picture", "first", seconds), ("Ready to use", "ready", seconds),
            ("Ready, and the collection is open", "all", seconds), ("Processor time until then", "cpu", seconds),
            ("Memory", "memory", lambda v: f"{statistics.median(v):.0f} MB ({min(v):.0f}–{max(v):.0f})"),
            ("Processor when idle", "idle", lambda v: f"{statistics.median(v):.1f} %"),
            ("Processes", "processes", lambda v: f"{statistics.median(v):.0f}")]:
            rust, bruno = [[turn[key] for turn in turns[p]] for p in ("bruno-rs", "Bruno")]
            compared = "" if key in ("idle", "processes") else ratio(bruno, rust)
            rows.append([f"{name}: {title.lower()}", show(rust), show(bruno), compared])
    table(["", "bruno-rs", "Bruno", "Bruno / bruno-rs"], rows)


if __name__ == "__main__":
    parts = {"cli": cli, "files": files, "app": app}
    if len(sys.argv) != 2 or sys.argv[1] not in parts:
        sys.exit(__doc__)
    LOAD = os.getloadavg()[0]
    with tempfile.TemporaryDirectory(prefix="bruno-bench-") as folder:
        parts[sys.argv[1]](Path(folder))
