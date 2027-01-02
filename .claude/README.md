# Claude Code helpers for Logica

Skills and subagents for working on this repository with Claude Code. They carry the rules of
`CLAUDE.md`, `CONTRIBUTING.md` and `RELEASING.md` so a short request is enough. They hold no
vendor material. The facts in them come from the repository, so when a rule or command changes,
change the skill in the same pull request.

## Skills (`skills/<name>/SKILL.md`)

| Skill | For |
|---|---|
| `logica-pr` | The whole change flow: issue, branch, commit identity and header, changelog, PR, CI in the background, merge commit. |
| `logica-verify` | The definition of done in order, and the report of what was verified by tests, by eye or not run. |
| `logica-fuzz` | Running the fuzz, robustness and model tests, replaying a seed, soaking, and turning a failure into an issue and a test. |
| `logica-soak` | Starting, checking, stopping and summarising the three long soaks (hardware, software, fuzz). |
| `logica-bench` | The DLA-32 Plus on the bench: probe, load a design, stream test, and the hard limits. |
| `logica-gateware-build` | Simulating and building gateware on the pds-build server. |
| `logica-firmware` | Building the application firmware image, its size limit, tests and the install rules. |
| `logica-contract` | Changing a command's types: regenerating the contract, breaking changes, undo inverse and lease. |
| `logica-decoder` | Adding or changing a protocol decoder in `crates/protocols`. |
| `logica-delegate` | Briefing worker agents: template, limits, worktrees, report shape. |

## Subagents (`agents/<name>.md`)

| Agent | Model | For |
|---|---|---|
| `logica-worker` | Sonnet | One change end to end through a pull request. |
| `logica-architect` | Opus | Design of the store, engine or formats, written into an issue before code. |
| `logica-investigator` | Sonnet | Read-only investigation; writes facts, options and a recommendation into an issue. |
| `logica-verifier` | Sonnet | Runs the definition of done and reports; fixes nothing. |
| `logica-bench` | Opus | Hardware and gateware on the bench, under the hard limits. |
| `logica-ui` | Sonnet | The Electron and React window, with end-to-end tests. |
| `logica-docs` | Sonnet | Keeps docs, `docs/progress.md` and the changelog true to the code. |

## Limits that apply everywhere

Never push to `main`, force-push or delete a remote branch. Never install, replace or erase a
bootloader image, and never install firmware without the maintainer's yes for that one
installation. Only `logica-bench` may switch the DLA's PWM outputs, for development and tests, and
leaves them off. No Buffer mode work unless asked. At most five agents at once, each in its own
worktree, with `-j 4` (`-j 2` when more than three run), deleting its `target` folder at the end. The soak harnesses live outside the repository (a sibling folder `../logica-local/` that may not
exist on your machine).
