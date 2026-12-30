# Agent rules

## Board and tickets

- Board: https://github.com/users/nawtyjohn/projects/1
- Every PR has a ticket on the board, and its body says `Closes #N`.
- Columns: Todo, In Progress, In review, Ready For Review (waiting for merge), Blocked, Done.
- Blocked: set **Blocked on** (why, and who can unblock) and comment on the ticket.
- Only the repository owner merges.
- Agents never run `list`, `save`, `run` or `logout` while testing: they use real bulbs and the stored login.

## Review gate

Every PR goes through a review-implement-pr cycle. The `review-gate` status is red until the
**current head commit** has all of these:

1. A visible PR comment or review from the reviewer containing, on its own line,
   `Acceptable to merge on head <full 40-character sha>`, plus at least 200 characters of review.
2. The label `review-acceptable`.
3. Every review thread answered and resolved, or, if there are no threads,
   `No findings on head <full 40-character sha>` on its own line in the verdict.

Only the reviewer posts the verdict and adds the label. `Changes requested on head <sha>` withdraws it.
A new push needs a new verdict, unless it only merges `main` into the branch.

A verdict counts only if:

- its writer is an owner, member or collaborator of the repository;
- the 200 characters, counted without spaces or punctuation, include at least 25 different words of
  three or more letters;
- its line is not quoted or in code, and the body has no raw HTML beyond simple formatting tags.

A line `Claude review started on head <sha>` from such an account keeps the status red until
`Claude review complete on head <sha>`, and the verdict must be no older than that completion.

Resolving a thread, or posting the verdict as a PR review, starts no run, so the status can take about
an hour or more to change. A PR comment from an owner, member or collaborator, or adding the label,
re-evaluates at once.

When the scripts or the workflow change, run `node --test .github/scripts/*.test.cjs`: CI does not.

### Owner step: allow the trigger

GitHub blocks `pull_request_target` in public repositories unless an Actions event policy allows it.
Without one, opening, pushing to or labelling a PR publishes no status; only comments and the hourly
schedule do. The repository owner:

1. Under **Settings**, **Actions**, **Policies**, allows `pull_request_target` for
   `.github/workflows/review-gate.yml` only.
2. After the workflow is on `main`, pushes to an open PR and confirms that a Review gate run starts.

Run `cargo test` and `cargo clippy --all-targets` before a verdict: the gate does not check them.

Do not merge while the status is red.
