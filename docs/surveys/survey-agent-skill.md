# Survey: an agent skill

**Status:** Open since 29 December 2026. [How to answer](README.md#answering).

## The question

> Would you use a SKDrive skill, if we created one in this repository, that lets your agent work with
> your Google Drive files live?

A skill is a set of instructions an agent such as Claude Code loads when it needs them. This one would
tell your agent to:

1. **Decide whether it needs a folder on this PC** for as long as the session lasts.
2. **If it does, change the folder's policy** to Keep on this PC, and wait until the files are there.
3. **Work in the `SKDrive Kept` folder**, where they are ordinary files that open quickly and offline.
4. **Put the policy back at the end**, for example to Cloud only, so the space is freed.

## Good to know before answering

- **Nothing is built.** Today only SKDrive's window changes a policy, so the skill would need a small
  command to go with it.
- **Edits are real.** What an agent saves in `SKDrive Kept` is uploaded to Google, and in a shared folder
  everyone gets it. Deleting there doesn't delete from Google: the file is downloaded again.
- **Space is freed only when it is safe.** SKDrive keeps a copy until Google has it, whatever the policy says.
- **Some files can't be kept:** Google Docs, Sheets and Slides, and anything in Shared with me.

How policies work is in [Keep choices](../feats/keep-choices/design-keep-choices.md).

## Still to decide

- **What to put back.** The policy the folder had before is safer than always Cloud only, which would
  clear a folder you had chosen to keep.
- **A session that ends suddenly** never reaches step 4. Something else has to put the policy back.
- **Two agents in one folder.** The first to finish must not clear it for the other.
- **Asking first.** Whether your agent may change a policy by itself, or only above a certain size.

## Answers

Would you use it: Yes, No or Maybe. Then why, in a sentence.

| Date | Who | Would you use it? | Why, or what it would need |
| --- | --- | --- | --- |
| 30 December 2026 | ShinkuKira21 | Yes | It works with my workflow, if it puts back the policy the folder had before. |

---

*Last updated: 29 December 2026. Author(s): ShinkuKira21.*
*This document is a record.*
