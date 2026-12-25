#!/usr/bin/env python3
"""Draw the design surface and copy the charts from a check.py output directory. Usage: surface.py OUTPUT_DIR"""
import html, json, pathlib, re, shutil, sys

here, out = pathlib.Path(__file__).resolve().parent, pathlib.Path(sys.argv[1])
e = html.escape
results = json.loads((out / "results.json").read_text())
fixes = json.loads((here / "fixes.json").read_text())
PLATFORMS = {"mac": "Mac", "windows": "Windows"}
PROMISES = [
    ("My message, files and settings apply only to the chat I'm looking at.", [("chat_scope", None)]),
    ("After an account change, nothing from the old account is shown or saved.",
     [("account_settings", None), ("login_change", ["NoWrongAccountMessageAfterTheSwitch"])]),
    ("Undo always tells me truthfully what was recalled and what was sent.", [("folder_undo", None)]),
    ("Nothing the other app does makes me restart setup or lose what I was doing.", [("two_apps", None)]),
    ("Cancel stops the action, or tells me it already happened.", [("login_change", ["CancelStopsItOrTellsYou"])]),
    ("A saved chat never loses or hides messages unless I delete them.", [("chat_history", None)]),
]


def rules(model):
    return dict((n, s) for s, n in re.findall(r"^  /// (.+)\n  (?:val|temporal) (\w+)", (here / f"models/{model}.qnt").read_text(), re.M))


def paths(model, platform):
    text = (out / f"{model}-{platform}-today/out/report.md").read_text()
    found = {}
    for block in re.split(r"^## ", text, flags=re.M)[1:]:
        m = re.match(r"(\w+) breaks", block)
        if m:
            steps = re.findall(r"^\d+\. (.+)$", block, re.M)
            found[m[1]] = [("", steps[0])] + [tuple(s.split(": ", 1)) for s in steps[1:]]
    return found


def row(text, cls=""):
    return f'<p class="{cls}">{e(text)}</p>'


def btn(*names, off=()):
    return '<div class="btns">' + "".join(f'<span class="btn{" off" if n in off else ""}">{e(n)}</span>' for n in names) + "</div>"


def switch(name, on):
    return f'<p class="switch"><span>{e(name)}</span><i class="{"on" if on else ""}">{"On" if on else "Off"}</i></p>'


def draw(model, s):
    """The window's title and body for one state label. Lines marked `hidden` are true but not on screen."""
    has = lambda t: t in s
    if model == "chat_scope":
        title = s.split(" on screen")[0]
        b = row("New chat" if title == "New chat" else "Messages of " + title.lower().replace("chat a", "chat A").replace("chat b", "chat B"), "bubble")
        if has("file attached"): b += row("notes.pdf", "chip")
        b += btn("Message", "Send")
        for t in ("messages go to Chat A", "collect request out", "tool request out", "next send collects", "old tools kept", "file in unsent chat"):
            if has(t): b += row(t[0].upper() + t[1:], "hidden")
        if "; sent to" in s: b += row("Sent to" + s.split("; sent to")[1], "result")
        return title, b
    if model == "account_settings":
        b, title = "", "Set up" if has("Setting up again") else "Gateway"
        m = re.search(r"Settings shows (\w+), training box (\w+)", s)
        if m:
            title = "Settings"
            b += row(f"{m[1]} account's profile", "field") + switch("Use for training", m[2] == "on")
        if has("unsaved profile edit"): b += row("Unsaved edit: " + re.search(r"edit from the (\w+)", s)[1] + " account's bio", "field")
        m = re.search(r"History shows (\w+)", s)
        if m: b += row(f"History: {m[1]} account's contributions", "bubble")
        if has("Setting up again"): b += row("Sign in as someone else", "muted")
        b += row(s.split(";")[0], "hidden")
        if has("not chosen"): b += row("Training granted, not chosen", "result")
        if has("profile published"): b += row(re.search(r"(\w+) profile published", s)[1] + " profile published", "result")
        return title, b
    if model == "login_change":
        sheet = s.split(",")[0]
        body = {"Settings": row("NEAR AI account") + btn("Sign in"), "Confirm the switch": row("Use the new login for this account?") + btn("Cancel", "Switch"),
                "Switching": row("Switching...") + btn("Cancel"), "Switched": row("NEAR AI account: new login"), "Sheet closed": row("NEAR AI account: old login")}[sheet]
        if has("wrong-account message"): body += row("This is another account.", "result")
        if has("switch still running"): body += row("The switch is still running", "hidden")
        if has("account moved but"): body += row("The account has moved. This computer has the old login.", "result")
        return ("Settings" if sheet in ("Settings", "Sheet closed") else sheet), body
    if model == "folder_undo":
        b = row("my-project, 2 traces")
        if s.startswith("Folder"): b += btn("Submit all")
        if s.startswith("Undo card,"): b += '<div class="card">' + row("Submitted 2 traces.") + btn("Undo") + "</div>"
        if s.startswith("Undoing"): b += row("Undoing...", "muted")
        if has("says already gone out"): b += row("Too late to undo: it has already gone out.", "card")
        if has("says Undone"): b += row("Undone. It stays on this computer.", "card")
        for n, w in re.findall(r"(\d) (sent|recalled|waiting to send)", s): b += row(f"{n} {w}", "hidden")
        if has("held for review"): b += row("One more trace is held for review", "hidden")
        if s.startswith("Undo card gone"): b += row("No message" if has("no message") else "Not what happened", "result")
        return "Traces", b
    if model == "two_apps":
        g = re.search(r"Gateway (open|closed), ([^,]+)", s)
        b = '<div class="card">' + row(f"Gateway {g[1]}", "strong") + (row(g[2][0].upper() + g[2][1:]) if g[1] == "open" else "")
        if has("asked for folders again"): b += row("Choose your folders", "result")
        if has("setup answers lost"): b += row("Your answers are gone", "result")
        b += '</div><div class="card">' + row("Chat open" if has("Chat open") else "Chat closed", "strong")
        for t, w, cls in (("signing in in the browser", "Finish signing in in your browser", ""), ("sign-in lost", "Sign-in lost", "result"), ("signed in", "Signed in", ""),
                          ("reply streaming", "Reply being written", "bubble"), ("reply complete", "Reply", "bubble"), ("reply cut", "Reply cut off", "result"),
                          ("temporary chat open", "Temporary chat", "bubble"), ("temporary chat lost", "Temporary chat lost", "result")):
            if has(t): b += row(w, cls)
        b += "</div>"
        m = re.search(r"(Chat|Gateway) runs the service", s)
        return "Desktop", b + (row(m[0], "hidden") if m else "")
    if model == "chat_history":
        if s.startswith("Chat window closed"):
            b = row("Window closed", "muted")
        else:
            b = row("First question", "you")
            b += row("Deleted", "result") if has("first reply deleted") and not has("regenerating") else row("Writing...", "muted") if has("regenerating") else row("Blank reply", "result") if has("finished reply blank") else row("First reply", "bubble")
            b += row("Second question and reply deleted", "result") if has("later messages deleted") else row("Second question", "you") + row("Second reply", "bubble")
            if has("part missing"): b += row("Messages missing, nothing says so", "result")
        for t in ("other app runs the service", "long chat"):
            if has(t): b += row(t[0].upper() + t[1:], "hidden")
        return "Chat", b
    raise ValueError(model)


def strip(model, path):
    h = ""
    for i, (step, state) in enumerate(path):
        if step: h += f'<div class="step">{e(step[0].upper() + step[1:])}</div>'
        title, body = draw(model, state)
        end = " end" if i == len(path) - 1 else ""
        h += f'<figure class="frame{end}"><div class="win"><div class="bar">{e(title)}</div><div class="body">{body}</div></div><figcaption>{e(state)}</figcaption></figure>'
    return f'<div class="path" tabindex="0" role="region" aria-label="Steps that break it">{h}</div>'


shutil.rmtree(here / "charts", ignore_errors=True)
(here / "charts").mkdir()
sections = table = ""
for n, (promise, parts) in enumerate(PROMISES, 1):
    verdict = {}
    body = ""
    for model, only in parts:
        words = rules(model)
        names = only or list(words)
        broken = {p: paths(model, p) for p in PLATFORMS}
        for p in PLATFORMS:
            today, fixed = results[f"{model}-{p}-today"], results[f"{model}-{p}-fixed"]
            assert today["exit"] in (0, 1) and fixed["exit"] == 0 and not today["unchecked"], (model, p)
            verdict[p] = verdict.get(p, 0) + sum(r in broken[p] for r in names)
            assert set(broken[p]) == set(today["breaks"])
            for ext in ("svg", "mmd"):
                f = out / f"{model}-{p}-today/out/chart.{ext}"
                if f.exists(): shutil.copy(f, here / f"charts/{model}-{p}.{ext}")
        for r in names:
            on = [p for p in PLATFORMS if r in broken[p]]
            where = " and ".join(PLATFORMS[p] for p in on)
            body += f'<article class="{"broken" if on else "holds"}"><h3>{e(words[r])}</h3><p class="where">{"Breaks on " + where if on else "Holds on Mac and Windows"}</p>'
            if on:
                cause, *options = fixes[r]
                body += f"<p>{e(cause)}</p>"
                same = len(on) == 2 and broken["mac"][r] == broken["windows"][r]
                for p in on[:1] if same else on:
                    if len(on) == 2 and not same: body += f'<p class="which">{PLATFORMS[p]}</p>'
                    body += strip(model, broken[p][r])
                body += '<table class="fixes"><thead><tr><th>Fix</th><th>What it costs you</th></tr></thead><tbody>'
                for k, (what, cost) in enumerate(options):
                    body += f'<tr><td>{"<b>Recommended.</b> " if k == 0 else ""}{e(what)}</td><td>{e(cost)}</td></tr>'
                body += "</tbody></table>"
            body += "</article>"
        body += '<div class="charts">'
        for p in PLATFORMS:
            if (here / f"charts/{model}-{p}.svg").exists():
                states = results[f"{model}-{p}-today"]["states"]
                body += f'<figure><figcaption>{PLATFORMS[p]}, {states} states checked</figcaption><div class="chart" tabindex="0" role="region" aria-label="{PLATFORMS[p]} chart"><img src="../charts/{model}-{p}.svg" alt="Checked chart, {PLATFORMS[p]}"></div></figure>'
        body += "</div>"
    word = lambda p: f'<td class="{"bad" if verdict[p] else "good"}">{"Breaks" if verdict[p] else "Holds"}</td>'
    table += f'<tr><td><a href="#promise-{n}">{n}. {e(promise)}</a></td>{word("mac")}{word("windows")}</tr>'
    sections += f'<section id="promise-{n}"><h2>{n}. {e(promise)}</h2>{body}</section>'

page = (here / "surface.template.html").read_text().replace("{{TABLE}}", table).replace("{{SECTIONS}}", sections)
(here / "mocks/index.html").write_text(page)
print("wrote", here / "mocks/index.html")
