# AGENT.md

Read this first if you are an automated agent working on this repository.

## Order of reading

1. This file.
2. [docs/working-protocol.md](docs/working-protocol.md): how work proceeds here.
3. [docs/philosophies/philosophy-file-safety.md](docs/philosophies/philosophy-file-safety.md): rules no change may break.
4. [docs/roadmaps/roadmap.md](docs/roadmaps/roadmap.md): the current plan.
5. The design under [docs/feats/](docs/feats/README.md) for the feature you are working on.

## What this repository is

SKDrive is a Linux desktop app for Google Drive, built with Rust and Tauri on top of
rclone. People will delete their originals because SKDrive said it was safe, so being
right matters more than being quick.

## Knowledge, then docs, then code

Findings and decisions are recorded in the project's CJB (Clanker Job Board) Knowledge and
approved there. Approved knowledge is written into `docs/`. Code is built from the docs.
If you have access to CJB, read the board and search its knowledge before you start. If you
don't, the docs are enough to work from.

## Branches

- `master`: docs, plus work that has been accepted.
- `lanes/<name>`: one piece of work each, started from `master`.

Merging into `master` and pushing are the maintainer's decisions. The one exception is a
[survey answer](#surveys).

## Surveys

[docs/surveys/](docs/surveys/README.md) holds open questions about what to build next. When the task you
were given is finished, check for one the person you are working with hasn't answered, and ask them once:

> Can you answer this question?
>
> - **A) Recommended:** the answer you think suits them
> - **B)** another answer you suggest
> - **C)** another answer you suggest
> - **D) Other:** they type their own

Tell them that their answer is public, and that they can skip it. Once they choose, append their answer to the survey
and push that one change to `master`, or open a pull request if they can't push. Never answer for them.
Follow [the steps for agents](docs/surveys/README.md#for-agents).

## This repository is public

Never commit rclone's configuration, credentials, private paths, or the names of anyone's
files or shared folders.

## Documentation shape

Every document in `docs/` ends with two lines:

```
*Last updated: {date}. Author(s): {git-username}, {git-username}...*
*This document is a {design | philosophy | plan | record | placeholder}.*
```

Authors are people whose username appears in this repository's commit history. An agent's
name does not appear in a footer.
