# Reviewing: details for AGENTS.md

## Reviewing a PR

- Read every existing review and comment first, and review the PR's exact
  head commit.
- A reviewer may lack context the author has. Authors answer a finding with
  the reason instead of silently changing course, in a new comment rather than
  an edit, so other people's agents see the reply.
- After a full first round, later rounds review only what changed since the
  last reviewed commit.

## Approving fork CI runs

A fork PR's `pull_request` CI run gets a read-only `GITHUB_TOKEN` and no
repository secrets. The realistic harm of approving one is wasted runner time,
unless a privileged job consumes what it produces.

### Before approving

- Only approve runs for a PR's current head: runs queued for commits a later
  push replaced test code nobody will merge.
- Inspect changes to anything that changes what CI executes:
  `.github/workflows/`, `**/build.rs`, `**/Cargo.toml`, `Cargo.lock` (new
  crates and their build scripts), `.cargo/config.toml`, `rust-toolchain.toml`.
- Scan the PR's added Rust lines for things a larp change has no reason to do
  in CI: network access, spawning processes, reading tokens or the
  environment wholesale, encoded blobs.

### Invariant for privileged workflows

Jobs triggered by `workflow_run` or `pull_request_target` run with the base
repository's permissions. They must never check out PR code or read artifacts
from a PR's run; reading the PR's metadata through the API (files, labels,
line counts) is safe.

## Reporting findings

- Label each finding by two questions, reachability first, then impact.
  **Reachable** means a supported input or setting, or a plausible next
  change, gets there; **unreachable** means none does today (a shape no
  program has), and the finding names the trigger that would.
  - **blocker**: reachable, with wrong behaviour, data loss, a crash, or a
    broken invariant or hard rule.
  - **should**: a rule broken, or reachable with a harmful effect; fix
    before merge.
  - **nit**: style or wording, or reachable with an effect that is harmless
    or undoes itself; say the mechanism that makes it harmless. Optional.
  - **latent**: unreachable today, whatever its impact; a follow-up note with
    its trigger, and a suggested fix when that fix is small. It never holds
    the PR.
- Tie each finding to a concrete failure (the input or state, then the wrong
  result) or to a rule by name (from AGENTS.md or `docs/agents/`). A finding
  with neither is a nit at most.
- List problems the PR did not introduce in a separate list, labelled
  pre-existing.
- End with what you did not check (a platform, a path, hardware runs).
- Verdict (AGENTS.md section 4): any blocker or should is `REQUEST-CHANGES`;
  only latent findings and nits is `APPROVE`, or `COMMENT` while a needed
  runtime or hardware check hasn't run. Pre-existing problems alone never
  block.

Accepted: "should: `batch.rs:114` clears `buf`, then line 120 reads
`buf.len()`, so an empty batch reports the previous batch's size. Read the
length before the clear."

Rejected: "This might cause issues on some systems; consider more testing."

Accepted: "nit: `helper.py:51` a TERM landing between `Popen` and the
assignment leaves the child running, but the child is the launcher's
watchdog (`while kill -0 <launcher pid>; do sleep 1; done`), which exits
within a second of the launcher, so the effect undoes itself. Blocking the
signals across the spawn would close it."

Accepted: "latent: `mod.rs:836` a one-wave program whose lane pairs are
refused falls back to the split form, which can hang on 32-lane hosts. No
program in the title has that shape today; the trigger is a loop-barrier
program that writes memory outside its group." (with an `APPROVE`)

Rejected: `REQUEST-CHANGES` for a fallback path that no program in the title
reaches, without naming an input that would reach it.
