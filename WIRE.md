# Wire format v1

Request on stdin, response on stdout. Every request line ends in LF (the last line too).

    CB1 PLAN
    APPLY <0|1>
    TITLE <hex-title>
    BRANCH <hex-branch>
    BUMP <hex-version-bump>          already-normalized: "", none, patch, minor or major
    COMMIT <hex-commit-message>
    CHANGES <n>                      decimal digits only, 1-4 of them (0..=512)
    PATH <hex-path>                  \
    ACTION <hex-action>               | repeated n times, four lines per change
    CONTENT <hex-content>             |
    PATCH <hex-patch>                /
    TESTS <m>                        decimal digits only, 1-4 of them (0..=256)
    TEST <hex-test-command>          exactly m lines

Hex is lowercase `[0-9a-f]` pairs; decoded bytes must be UTF-8. An empty field is an empty line
tail after its prefix (`BUMP ` with a trailing space). Nothing may follow the last line.

The request describes one plan's gate fields, after the lenient JSON extraction of
`Plan::from_value` has produced them (field aliases resolved, title trimmed):

- `ACTION` is the raw action string. The core normalizes it exactly like `plan::normalize_action`
  with `has_patch = !patch.is_empty()` and `has_content = !content.is_empty()`:
  empty -> `patch` / `update` / `note`; `modify|change|replace|full|rewrite` -> `update`;
  `new|add` -> `create`; `diff|unified_diff|apply` -> `patch`; otherwise the trimmed lowercase
  action is kept as-is.
- `BUMP` is the already-normalized version bump string.
- `COMMIT` is the full commit message.

## Decision

The core applies the checks of `Plan::validate` in the same order, then the `build` gate from
`cmd_build`:

1. title not empty (`empty_title`)
2. branch starts with one of the allowed prefixes (`bad_branch_prefix`)
3. branch is at most 90 bytes and only `[A-Za-z0-9/_.-]` (`bad_branch_chars`)
4. for each change, in order:
   - repo-relative path only (`empty_path`, `repo_relative`, `forbidden_path`, `empty_segment`;
     `forbidden_path` covers any `..` or `.git` segment and a `.github` segment when the path
     contains `secrets`)
   - content at most 400000 bytes (`content_too_large`)
   - patch at most 400000 bytes (`patch_too_large`)
   - when the patch has a non-blank line: every `+++ ` target path is validated like a path
     (quotes trimmed, leading `b/` dropped, `/dev/null` ignored) and at least one target exists
     (`no_patch_target`, or the path refusal code of the first bad target)
   - a `patch` action with no patch target and no content (`patch_no_diff`)
5. version bump is one of `""`, `none`, `patch`, `minor`, `major` (`bad_version_bump`)
6. commit message is at most 4000 chars (`commit_too_long`)
7. every test command starts with `cargo`, uses subcommand `fmt|clippy|test|doc|build|check` and
   contains only `[A-Za-z0-9-_.=/,:+]` (`bad_test_command`)
8. `APPLY 1` with zero writable changes (`no_writable`)

A change is writable when its normalized action is not `note`, and either it has a non-blank
patch or (it has non-empty content and its action is `""`, `create`, `update` or `modify`).
Everything else is a note.

The derived subject is the first line of `COMMIT`, trimmed, when that line is a Conventional
Commit title (`<type>(scope)?: <summary>`, type in `feat fix docs chore refactor test perf build
ci revert`, non-empty summary, trailing `!` allowed); otherwise `<kind>(community): <title>`
where `kind` is the branch prefix before the first `/` when it is an allowed prefix (else `feat`)
and `title` has newlines/carriage returns replaced by spaces and is cut to 64 chars.

Response, one line + LF:

    OK <mode> <writable> <notes> <hex-subject> <hex-branch>
    REFUSE <code>          empty_title | bad_branch_prefix | bad_branch_chars | empty_path |
                           repo_relative | forbidden_path | empty_segment | content_too_large |
                           patch_too_large | no_patch_target | patch_no_diff | bad_version_bump |
                           commit_too_long | bad_test_command | no_writable
    ERR <code>             bad_header | bad_apply | bad_title | bad_branch | bad_bump | bad_commit |
                           bad_changes | bad_path | bad_action | bad_content | bad_patch | bad_tests |
                           bad_test | bad_hex | bad_utf8 | short_body | trailing_data | too_large

`mode` is `apply` when `APPLY 1` and the plan is valid (it has at least one writable change),
`dry-run` when `APPLY 0`. `writable` and `notes` are decimal counts; the subject and branch are
lowercase hex of their UTF-8 bytes.

Input above 1 MiB gets `ERR too_large`. A malformed request never yields `OK` or `REFUSE`; callers
must treat anything but a well-formed `OK`/`REFUSE` as a failed decision and fall back to the
Rust twin.
