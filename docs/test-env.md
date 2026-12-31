# Test environments for pull requests

`scripts/test-env.mjs` runs the app of a pull request, ready to be tested by hand. With Claude Code, ask "set up a test environment for PR 17" or run `/test-env 17`. It runs on your computer, since the app opens a window.

```bash
npm run test:env up 17        # installs everything, then opens the app
npm run test:env report 17    # Markdown report: commit, system, log errors
npm run test:env down 17      # removes its files
npm run test:env list
npm run test:env clean        # removes the shared binaries and Rust cache (several GB)
```

It needs Node, Rust stable and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). Systems: macOS Apple Silicon, Windows x64, Linux x64. A branch name works too (`up main`).

- Files go to `../<repo folder>-test-envs/`, as a git worktree. Your checkout is not touched. Reports are kept in its `reports/` folder after `down`.
- `up` installs the npm packages and the sidecars: official yt-dlp (checksum verified, refreshed daily), bgutil-pot and ffmpeg.
- The first build compiles every Rust dependency and takes several minutes. The next ones reuse them.
- The app uses its own identifier (`eu.stroyco.stroygetter-native.test`), so its history, settings and logs are separate from an installed StroyGetter. They are shared by all test environments and kept after `down`.
- Downloaded videos go to the usual download folder.
- Umami and GlitchTip are not configured in this build, so nothing is sent.
- One app at a time: they all use port 1420.

This is a development build. Before a release, also install a prerelease (**Actions → Bump version**, suffix `beta.1`).
