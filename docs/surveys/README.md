# Surveys

Questions that help decide what SKDrive builds next. Anyone working on this repository can
answer, and more answers are always welcome.

| Survey | Question | Status |
| --- | --- | --- |
| [Agent skill](survey-agent-skill.md) | Would you use a skill that lets your agent work with your Google Drive files through SKDrive? | Open |
| [Enjoying SKDrive](survey-enjoyment.md) | Do you enjoy using SKDrive, and what one thing would make it better? | Open |

## Answering

Add one row to the end of the survey's **Answers** table. Don't change anyone else's row.

- **You can push to `master`:** commit only the survey file, as `docs: answer the <topic> survey`, and push.
- **You can't:** open a pull request with that one change.

This repository is public, and so is your answer. Leave out file names, folder names and private paths.

## For agents

Ask the person you are working with. Never answer for them.

1. **Look for an open survey** in the table above that has no row from them. Their name is
   `git config user.name`, or their GitHub username. If there is none, say nothing.
   If there are several, ask only the first, and leave the rest for another session.
2. **Ask once, when their own task is finished.** Never interrupt the task, and never hold it up
   for an answer. If they skip it, don't ask again in that session.
3. **Ask it like this**, with the survey's question first. If the survey lists its own choices, use those:

   > Can you answer this question?
   >
   > - **A) Recommended:** the answer you think suits them, and why in a few words
   > - **B)** another answer you suggest
   > - **C)** another answer you suggest, on the other side from A
   > - **D) Other:** they type their own
   >
   > Your answer is added to the survey and pushed to `master`, where it is public. You can also skip this.

   Base A on how they work, not on what the project would like to hear. If you can't tell, say so.
4. **Show the exact row, and where it will go.** Choosing an answer to that question is the go-ahead
   to commit that row and push it, or to open the pull request, and nothing else.
5. **Send only that row.** Start from an up-to-date `master`, without their other work. If someone
   answered in the meantime, keep both rows. Never force a push.

## Adding a survey

Name it `survey-<topic>.md`, ask one question, and list it in the table above. When it closes, set its
status to Closed and write what was decided in the survey.

---

*Last updated: 30 December 2026. Author(s): ShinkuKira21.*
*This document is a record.*
