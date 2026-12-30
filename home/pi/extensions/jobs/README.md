# jobs

Background bash execution for pi. Forked and trimmed from [`cyzlmh/pi-extensions/pi-bg-tasks`](https://github.com/cyzlmh/pi-extensions/tree/main/pi-bg-tasks).

- `bash` — adds `run_in_background`; foreground commands auto-background on timeout or user steer.
- `jobs` — `list` or `stop` background jobs.
- `/jobs` — shows running and recent jobs.
- Push notifications on job exit; logs live in `/tmp/pi-jobs/`.
