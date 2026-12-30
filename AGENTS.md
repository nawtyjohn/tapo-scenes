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

Run `cargo test` and `cargo clippy --all-targets` before a verdict: the gate does not check them.

Do not merge while the status is red.
