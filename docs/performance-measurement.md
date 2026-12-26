# Performance measurement (before/after, same machine)

The Windows-11 restyle must not cost performance. This is the agreed procedure for proving it:
criteria are fixed **before** looking at results, both builds are measured on the same machine,
same Windows settings, same DPI, same wallpaper, same pinned apps, and the spread is reported,
not just the median. Binary size and "no new draw path" are supporting evidence, not proof.

## Criteria (fixed in advance)

| Metric | Pass |
|---|---|
| Median of each timed metric | within a small worsening of the old build (≤5% or ≤2 ms, whichever is larger) |
| 95th percentile of each timed metric | no large worsening (≤15% or ≤5 ms, whichever is larger) |
| Idle CPU (60 s, desktop idle) | no sustained increase (≤0.2 percentage points of one core) |
| Idle private memory (sum of WinRust processes) | ≤5% increase |
| Redraw count on hover / theme change | no increase in steady state; theme change repaints once |

If a metric fails, the change that caused it is found by bisecting districts, not by relaxing
the criterion after the fact.

## What to measure

1. **Startup to usable taskbar** — from logon (or from starting `topbar.exe` with Explorer's
   taskbar present) until the bar window exists and answers a click. 10 runs each build.
2. **Idle load** — 60 s with the desktop idle: CPU time and private bytes of `topbar.exe`,
   `rs-shell.exe`, `reshell.exe`, `rs-launcher.exe` (whichever are installed), sampled once
   per second. Report mean CPU and median memory.
3. **Start open** — Win key press to the Start flyout fully painted. 20 runs, alternating
   builds where possible to cancel thermal drift.
4. **Search open** — Alt+Space to the search window painted with the input focused. 20 runs.
5. **Explorer scroll** — a folder with ≥1,000 items, wheel-scroll from top to bottom at a
   fixed rate; record frame times (or total time and dropped frames by eye + recording).
   5 runs each.
6. **Input latency** — click a taskbar button / Start tile and measure to the visible press
   state or window raise, via 240 fps phone recording or a present-timing tool. 20 samples.
7. **Theme switch** — toggle Windows light/dark and accent colour with Start, Settings and
   Explorer open: each window follows once, no flicker loop, no sustained CPU afterwards.

## Method notes

- Measure the old build first, then the new build, then the old build again (A/B/A) so a
  machine that got slower during the session is visible in the numbers.
- Same power plan, plugged in, Windows Update not running, no other heavy work.
- Report median, p95, min, max and n for every timed metric. A single run proves nothing.
- Record Windows build, DPI scaling, monitor refresh rate, and which components are installed.
- Fresh-install, reset, and upgraded-with-saved-settings profiles are separate runs for the
  appearance checks; performance is measured on the upgraded profile (the real one).

## Script sketch (PowerShell, run on the Windows machine)

```powershell
# Idle load: 60 s of CPU + private memory for the WinRust processes
$names = 'topbar','rs-shell','reshell','rs-launcher','rust-explorer'
$rows = 1..60 | ForEach-Object {
    $p = Get-Process $names -ErrorAction SilentlyContinue
    [pscustomobject]@{
        cpu_s   = ($p | Measure-Object CPU -Sum).Sum
        priv_mb = [math]::Round(($p | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB, 1)
    }
    Start-Sleep 1
}
$cpuDelta = $rows[-1].cpu_s - $rows[0].cpu_s          # CPU-seconds over ~59 s
"Idle CPU: {0:N2}% of one core" -f (100 * $cpuDelta / 59)
"Idle private memory (median): {0} MB" -f ($rows.priv_mb | Sort-Object)[30]

# Startup to usable: time until the bar window exists after starting topbar
# (only with Explorer's taskbar present; do not run against a live shell replacement)
$sw = [Diagnostics.Stopwatch]::StartNew()
Start-Process topbar.exe
while (-not (Get-Process topbar -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 5 }
"topbar process up in {0} ms (window/click check still manual)" -f $sw.ElapsedMilliseconds
```

Start/search open times and input latency need a present timestamp; use a 240 fps recording
and count frames, or instrument locally. Do not invent numbers from process start alone.
