# Working protocol

How work proceeds on SKDrive, for people and agents.

## The order

1. **Knowledge.** Findings, decisions and their reasons are recorded in the project's CJB
   (Clanker Job Board) Knowledge as drafts. A draft is not fact until it is approved.
2. **Docs.** Approved knowledge and agreed designs are written into `docs/` on `master`,
   citing the knowledge entry and its revision.
3. **Code.** A lane builds what the doc describes. If the code has to differ, the doc is
   changed and agreed first.

CJB holds the jobs and the working record. This repository holds what is worth keeping, and
must make sense to a reader who has no access to CJB.

## Branches

| Branch | Holds |
| --- | --- |
| `master` | Docs, plus lanes that have been accepted |
| `lanes/<name>` | One piece of work: code, tests, an experiment or research |

- A lane starts from `master` and merges back into it when it is ready and approved.
- Only docs are committed directly on `master`.
- A lane that needs a doc changed puts that in a docs-only commit, so it can reach `master`
  before the code.
- The maintainer decides every merge into `master` and every push, except a
  [survey answer](surveys/README.md#answering), which anyone who can push may add.

## Roles

The maintainer decides and directs. A session, human or agent:

- finds the cause before proposing a fix
- says "I don't know" instead of guessing, and asks when something is ambiguous
- pushes back, with reasons, when an idea has a flaw or a simpler way exists
- states what was tested, what was not, and what is still a stub

## Feature status

Each feature's design says which of these it is:

| Status | Meaning |
| --- | --- |
| Idea | Wanted, but not designed |
| Proposed | A design exists, with open questions or awaiting approval |
| Approved | The design is agreed and can be built |
| Built | The code is on `master`, but not independently checked |
| Verified | Checked against its design and the [file safety rules](philosophies/philosophy-file-safety.md) |

## Writing docs

- One topic per file. Update the existing doc before adding another.
- Name files by kind: `design-<topic>.md`, `philosophy-<topic>.md`, `survey-<topic>.md`.
- Give every folder in `feats/` a `README.md` once it holds more than one document.
- Keep what has been checked apart from what is only proposed.
- End every doc with the two-line footer described in [AGENT.md](../AGENT.md).

---

*Last updated: 29 December 2026. Author(s): ShinkuKira21.*
*This document is a record.*
