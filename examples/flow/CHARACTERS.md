# Character Studio

Turn a story into a portrait, a character design sheet and a three-shot storyboard.
Look for the silver streak, jacket and pendant across Mira’s scenes. A person
reviews visual continuity. Axiom checks which identity revision is approved,
whether a request fits the remaining allowance and when a board can be published.

![Mira Sol with a generated turnaround, expressions and a storyboard set in her Martian bookshop](characters.png)

## Make a board

Start [Axiom Flow](README.md#open-the-studio) with `bash examples/flow/run.sh`.
Open [Character Studio](http://127.0.0.1:8190/characters). **View generated example**
opens the sample above without calling a model.

Install Pillow in the server's Python environment (`python3 -m pip install Pillow`).
Choose **Image provider**, add its key to the repository's local `.env` file
and click **Refresh**. The server also reads environment variables.

| Provider | Key | Daily allowance setting |
| --- | --- | --- |
| OpenRouter | `OPENROUTER_API_KEY` | `AXIOM_OPENROUTER_DAILY_LIMIT` |
| Google Gemini | `GEMINI_API_KEY` | `AXIOM_GEMINI_DAILY_LIMIT` |
| OpenAI | `OPENAI_API_KEY` | `AXIOM_OPENAI_DAILY_LIMIT` |

Each stage uses the selected provider. Switching clears consent and keeps
the board intact. Check the destination before sending a portrait or design.
The studio never retries with another provider automatically.

1. Check **Enable paid generation for this tab** to use the model.
   Enter a name and story. Include any visual details that matter. Choose
   **Generate portrait from brief** or **Upload character image** (PNG, JPEG
   or WebP up to 12 MB). Editing the story keeps the current portrait.
2. **Generate design** confirms the current portrait and sends it to the model
   with the saved brief.
   Check the face, wardrobe, accessories and expressions.
3. **Generate storyboard** uses the portrait and design as references.
   Regenerate a scene sheet if a shot drifts. Regenerating the design moves
   its dependent storyboard into **History** once the replacement succeeds.
4. **Export SVG** accepts the design and storyboard together, locks the revision
   locally and downloads all three images in one file. **Download prompt pack**
   saves their fingerprints and three prompts as JSON. Export never shares the
   board with anyone.

Valid edits save locally after a short pause. The studio saves a new portrait
immediately. Look for **Saved** beside the board name. If a save fails, the
editor keeps your changes. Saving cannot trigger a paid request.

Consent lasts for this tab and can be withdrawn by clearing the checkbox.
Each generation makes one paid request. A full run uses three requests, or two
with an upload. The default local allowance is 12 attempts per provider per
database each UTC day, including failures. A value of zero disables a provider.
At the limit, **Allow 3 more today** extends only that provider until midnight
UTC. Extending makes no model call. Provider charges and account quotas apply
independently.
A stale studio session reconnects automatically before dispatch.
Model retries are manual. Only send material you are comfortable sharing with
the provider. Uploading and saving alone stay local.

Open **Axiom checks** to inspect the identity approval, image fingerprints and
publication status. The generated design depends on the approved portrait.
The storyboard depends on both. The studio checks the revision and fingerprints
again when a render returns, so a result that arrives after an edit is discarded.

The browser converts uploads to JPEG with a maximum long edge of 1,280 pixels.
SQLite retains saved portraits and revisions. The [host](boards.py) hashes the stored
bytes. The [Axiom production rule](studio.ax) compares these digests with the
reviewed pair before acceptance and publication. Export requires the accepted
pair to remain intact. Any brief edit retires both generated sheets.
The [image adapter](artwork.py) prepares prompts and checks image decoding.
A successful verification cannot establish whether an illustration matches
the story or whether a human inspected it carefully.

## Revisit earlier work

Select a saved board and open **History**. Choose a revision or use **Older**
and **Newer** to browse saved briefs, portraits, designs and storyboards.
Replacing a design or storyboard within a revision also keeps the earlier pair.
Saved portraits appear alongside their briefs. Archived images use local
disk space and remain in the SQLite database.

**Start new board from this brief** copies the text, portrait and style settings.
The original board keeps its artwork and approvals. The copy starts with a fresh
identity review. Browsing and copying make no provider calls.

## Try a selective rebuild offline

With the sample drawing, choose **Export sample SVG** and change **Suit palette**.
Export the sample again and compare the revision numbers under the drawing.
The portrait and expressions keep their versions. The wardrobe and poses
share the new build revision.

## How the underlying reference recipes stay current

| Input change | Rebuild | Identity approval |
| --- | --- | --- |
| Upload, replace or remove an image | All four panels | Renew |
| Name, story or hair | Portrait, expressions and poses | Renew |
| Suit palette | Wardrobe and poses | Keep |
| Expression set | Expressions | Keep |

The [Axiom program](studio.ax) uses a single revision counter per board.
Each asset records when its recipe was built. If a parent is stale, its child
is stale even before the parent gets a new revision. A single build assigns
the same revision to all replacements. Reverting the text still counts as an
edit, so an earlier approval cannot silently become current again.

The `board_view` contract binds each response to one board snapshot. It specifies
the plan, the number of shots and the reference at each position. The Rust
bridge calls `board_view(b).to_json_value()`. A change to a record field flows
through to JSON without a second list of fields in the bridge.

The [storage adapter](boards.py) saves each revision as an immutable SQLite row.
A command includes the revision the operator saw. Axiom rejects a late command
or an attempt to edit and approve in the same request. A snapshot pins the
Axiom source. For an explicitly supported source change,
the host checks every stored revision in order before opening the board.
Each snapshot must match exactly one legal transition from its predecessor.
A missing revision or a different decision blocks the upgrade. The check
leaves saved rows untouched and cannot authenticate the operator.
The sample renderer draws saved recipes. Generated boards use the stored JPEGs.

The three-shot handoff follows the pattern of the
[n8n storyboard example](https://n8n.io/workflows/20982-build-and-review-product-video-storyboards-with-forms-and-manual-cicadas-handoff/).
Axiom binds the establishing shot to poses, the reaction to expressions and
the resolution to the portrait. Stale or unpublished revisions receive no
usable shot reference. The packet is for manual use. It is independent of n8n's
workflow format and integrations.

## Where the code runs

The two studios share the compiler build, native worker, HTTP server and
database. Character Studio uses a fixed dependency graph in Axiom. The Flow
editor runs configurable graphs with a host scheduler.

| Concern | Current owner | Boundary or gap |
| --- | --- | --- |
| Identity, dependency freshness, approval, publication and shot references | [Axiom](studio.ax) | Functions consume a trusted prior snapshot. Proofs cover the declared decisions. People assess the accuracy of the illustration. |
| Flow eligibility, simulated failures, approval lifetime, readiness and charging | [Axiom](flow.ax) and [studio.ax](studio.ax) | The host supplies observed events, attempt counts and receipt counts. |
| Input and output records | Axiom JSON boundaries and [Rust](bridge.rs) | Axiom checks typed fields and invariants. The host rejects extra brief fields. The generated JSON writer serializes the entire `BoardView` record, including the ordered shot references. |
| Generation eligibility and artwork review | [Axiom](studio.ax) | The production plan checks the revision and fingerprints. [Python](artwork.py) sends requests and decodes the images. |
| Flow graph validation | [Python](engine.py) | Checks graph shape and dependency order. |
| Flow scheduling | [Axiom](flow.ax) | Computes the next node index, retry count, status and approval from each step. |
| Durable state, HTTP and command dispatch | Python and SQLite | Axiom has file and logging capabilities. It lacks native transaction and HTTP server interfaces. The host is responsible for atomicity and operator access. |
| Drawing, forms, downloads and prompt text | [Browser](characters.js) | The browser supplies SVG and DOM APIs. Axiom chooses reference identities and revisions. The browser formats prompts and files. |

Run `bash examples/flow/run.sh test` to check both studios. The
[board tests](test_board.py) compare all seven combinations of edits against an
independent graph traversal. They check 400 combinations of production state,
image evidence and request timing. They also exercise invalid data, stale commands,
reverts and reopening the database. An optional audit with `--swap-args` reports
swaps of symmetric inputs, including the two dependency timestamps. These
survivors still count in the audit.
