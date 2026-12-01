"""Split a macOS `sample` call tree (all threads) into time categories.

A sample is charged by the frames on its stack, outermost first:
  output       PNG encoding (deflate, filters, crc)
  image        image/colorimage/kernelimage painting, compiled kernels
  composite    transparency groups, layers, blur (pscat::deep, psanim::raster),
               and tiny-skia's blend pipeline inside a fill/stroke/clip
  raster       fill/stroke/clip/rectfill: coverage and scan conversion
  path         path construction (moveto ... arc, flattening, matrices)
  gstate       gsave/grestore and colour/line state setters
  interpreter  anything else under pscat::interp (dispatch, name lookup,
               arithmetic and dict operators, Value clone/drop, malloc)
  unclassified the rest (thread start, idle, the host's own code)
Usage: python3 split.py file.sample"""
import re, sys
OUT = re.compile(r"miniz_oxide|png::|crc32|write_png|encode_png")
IMG = re.compile(r"pscat::image::|colorimage|kernelimage|pscat::kernel::")
COMP = re.compile(r"pscat::deep::|psanim::raster::|psanim::ops::mask_end|group_end|endgroup")
RAS = re.compile(r"Gfx::(fill|eofill|stroke|clip|eoclip|rect|paint|blend|shfill)|tiny_skia::(scan|painter|pixmap|mask|edge|path_geometry|stroker|dash|alpha_runs)|pscat::coverage::|ops::graphics::(fill|eofill|stroke|clip|eoclip|rectfill|rectclip|rectstroke|strokepath|ufill|ustroke|shfill|erasepage|initclip)\b")
PIPE = re.compile(r"tiny_skia::pipeline|RasterPipelineBlitter|blit_")
PATH = re.compile(r"Gfx::(moveto|lineto|curveto|arc|closepath|newpath|rmoveto|rlineto|rcurveto|flatten|path)|PsPath::|ops::graphics::(moveto|lineto|curveto|arc|arcn|arct|arc_common|arc_apply|closepath|newpath|rmoveto|rlineto|rcurveto|pathbbox|flattenpath|pathforall|pop6)\b|ops::matrix::")
GST = re.compile(r"ops::graphics::(gsave|grestore|setrgbcolor|setgray|setlinewidth|setalpha|setblendmode|setlinecap|setlinejoin)\b|Gfx::(gsave|grestore)")
INTERP = re.compile(r"pscat::interp::")
ORDER = [("output", OUT), ("image", IMG), ("composite", COMP), ("raster", RAS), ("path", PATH), ("gstate", GST)]
line_re = re.compile(r"^([ +!:|]*)(\d+) (.+)$")
tot = {}
def classify(names):
    for i, n in enumerate(names):
        for c, rx in ORDER:
            if rx.search(n):
                if c == "raster" and any(PIPE.search(m) for m in names[i:]):
                    return "composite"
                return c
    return "interpreter" if any(INTERP.search(n) for n in names) else "unclassified"
stack = []  # [depth, count, childsum, name]
def flush(upto):
    while stack and stack[-1][0] >= upto:
        names = [s[3] for s in stack]
        d, n, ch, name = stack.pop()
        c = classify(names)
        tot[c] = tot.get(c, 0) + max(n - ch, 0)
started = False
for raw in open(sys.argv[1]):
    if raw.startswith("Call graph:"): started = True; continue
    if not started: continue
    if raw.strip() == "" or raw.startswith("Total number"): break
    m = line_re.match(raw.rstrip("\n"))
    if not m: continue
    depth = len(m.group(1)); n = int(m.group(2)); name = m.group(3)
    flush(depth)
    if stack: stack[-1][2] += n
    stack.append([depth, n, 0, name])
flush(-1)
allc = sum(tot.values())
work = allc - tot.get("unclassified", 0)
for c in ["interpreter", "path", "raster", "composite", "gstate", "image", "output", "unclassified"]:
    v = tot.get(c, 0)
    print(f"{c:12s} {v:6d} {100*v/allc:5.1f}%  {'' if c=='unclassified' else f'{100*v/max(work,1):5.1f}% of work'}")
print(f"{'total':12s} {allc:6d}")
