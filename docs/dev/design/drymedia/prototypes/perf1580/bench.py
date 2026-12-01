"""CPU time (user+sys of the child), best of N, for pscat (and gs) runs.
Usage: python3 -I bench.py REPO N name:page:dpi:prelude:file [...]
prelude is PostScript put in front of the file (may be empty)."""
import os, sys, subprocess, tempfile
repo, N = sys.argv[1], int(sys.argv[2])
PS = os.path.join(repo, "target/release/pscat")
tmp = tempfile.mkdtemp()
def cpu(cmd, stdin_data):
    best = None
    for _ in range(N):
        r0 = os.times()
        p = subprocess.run(cmd, input=stdin_data, cwd=repo, capture_output=True)
        r1 = os.times()
        if p.returncode != 0:
            return None, p.stderr.decode()[-300:]
        t = (r1.children_user - r0.children_user) + (r1.children_system - r0.children_system)
        best = t if best is None else min(best, t)
    return best, ""
for spec in sys.argv[3:]:
    name, page, dpi, prelude, f = spec.split(":", 4)
    src = (prelude + "\n").encode() + open(os.path.join(repo, f), "rb").read()
    w, h = map(int, page.split("x")); d = int(dpi)
    out = os.path.join(tmp, name + ".png")
    t, err = cpu([PS, "--dpi", dpi, "--page", page, "--png", out, "-"], src)
    gcmd = ["gs", "-q", "-dNOSAFER", "-dBATCH", "-dNOPAUSE", "-sDEVICE=png16m",
            f"-r{d}", f"-g{w*d//72}x{h*d//72}", "-sOutputFile=" + out + ".gs.png", "-"]
    g, gerr = (cpu(gcmd, src) if os.environ.get("GS") else (None, "not run"))
    print(f"{name:24s} pscat {t if t is None else round(t,3)!s:>8}  gs {g if g is None else round(g,3)!s:>8}  {err.strip()[:120]} {'' if g is not None else gerr.strip()[:80]}", flush=True)
