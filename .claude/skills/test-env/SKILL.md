---
name: test-env
description: Set up and run the app of a pull request or a branch to test it by hand, guide the tests, write a test report, and clean up. Use when asked to test a PR, prepare or remove a test environment, or write a test report.
---

# Test environment

Everything goes through `node scripts/test-env.mjs` (details in `docs/test-env.md`). It must run on the user's own computer, because the app opens a window: from a cloud session, say so and stop. Speak the user's language.

## 1. Set up

1. If no PR is named, list the open ones and ask which to test.
2. Run `node scripts/test-env.mjs up <pr>` in the background: it keeps running as long as the app is open. The first build takes several minutes. Watch the output until the app starts, then tell the user.
3. If it fails, read the output. A missing Rust toolchain or Tauri prerequisite is the usual cause: tell the user what to install. Do not work around a build error of the PR, it is a test result.
4. If port 1420 is taken, another copy of the app is running in dev: ask the user to close it.

## 2. Guide the tests

Build a short checklist from the PR description (its "Testing" section names what was never tested) and from the diff. Include one download of an existing source, to catch regressions. If the user has their own checklist, use that one.

- Go through it a few items at a time and note each answer: OK, failed, or not tested.
- On a failure, note the link used and the exact message, and look at the output of `up`, which holds the app's logs.
- The browser cookies setting uses the user's own accounts: never turn it on or ask for it without saying so.
- Never mark a test as passed unless the user confirmed it or you checked it yourself. Say which.
- Report bugs, do not fix them in the test environment.

## 3. Report

1. Run `node scripts/test-env.mjs report <pr>`. It prints the path of a Markdown file.
2. Fill in the Results table from the answers, "not tested" included. Start the file with a one-line summary, such as "9 passed, 1 failed, 2 not tested".
3. Under the table, describe each failure: steps, link, expected, actual, and the log lines that match.
4. Remove from the log section what has nothing to do with the tests, and anything private (tokens, user names in paths, private links).
5. Show the whole report in a code block, ready to copy, and give its path.

Do not post it on GitHub unless the user asks.

## 4. Clean up

When the user is done, ask them to close the app, then run `node scripts/test-env.mjs down <pr>`. Reports are kept. Suggest `clean` only when no more PRs are to be tested: the next build will be slow again.
