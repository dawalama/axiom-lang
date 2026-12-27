# Character Studio

Design a character, approve the identity and publish a reference sheet with a
three-shot prompt pack. A wardrobe edit changes the suit and the poses that show it.
The portrait and expression sheet keep their original versions.

![A published reference sheet for Mira Sol, with three expressions, a suit palette and three poses](characters.png)

## Try a selective rebuild

Start [Axiom Flow](README.md#open-the-studio) with `bash examples/flow/run.sh`.
Open [Character Studio](http://127.0.0.1:8190/characters) in the same browser.

1. Use the sample brief or enter a name and story. Select **Save brief**,
   **Approve identity**, **Build 4 assets** and **Publish board**.
2. Download the SVG and the JSON prompt pack. Keep the two files together.
   Each shot names the reference to use and its asset revision.
3. Change the suit palette and select **Apply changes**. The board shows the
   saved artwork with stale labels. Select **Build 2 assets**, then publish.
4. Reload the page and choose the saved board. Compare the version numbers
   under the four panels. Try a hairstyle edit and see why approval is needed.

The local renderer draws a stylized explorer from a fixed set of shapes and
palettes. Name and story provide identity and prompt context. The style controls
determine the drawings. There is no image upload, text-to-image inference or
model call. Publishing marks a revision ready for local export. Nothing leaves
your computer.

## How the references stay current

| Input change | Rebuild | Identity approval |
| --- | --- | --- |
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
The browser draws the recipe saved at each asset revision. The stored
artifacts are recipes, not
archived image bytes. Rendering can change if the drawing code changes.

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
| Identity, dependency freshness, approval, publication and shot references | [Axiom](studio.ax) | Functions consume a trusted prior snapshot. Proofs cover the declared decisions, not the accuracy of an illustration. |
| Flow eligibility, simulated failures, approval lifetime, readiness and charging | [Axiom](flow.ax) and [studio.ax](studio.ax) | The host supplies observed events, attempt counts and receipt counts. |
| Input and output records | Axiom JSON boundaries and [Rust](bridge.rs) | Axiom checks typed fields and invariants. The host rejects extra brief fields. The generated JSON writer serializes the entire `BoardView` record, including the ordered shot references. |
| Graph validation and scheduling | [Python](engine.py) | Topological order, graph shape and the next node index are host decisions. These are candidates for verified library functions. |
| Durable state, HTTP and command dispatch | Python and SQLite | Axiom has file and logging capabilities. It lacks native transaction and HTTP server interfaces. The host is responsible for atomicity and operator access. |
| Drawing, forms, downloads and prompt text | [Browser](characters.js) | The browser supplies SVG and DOM APIs. Axiom chooses reference identities and revisions. The browser formats prompts and files. |

Run `bash examples/flow/run.sh test` to check both studios. The
[board tests](test_board.py) compare all seven combinations of edits against an
independent graph traversal. They also exercise invalid data, stale commands,
reverts and reopening the database. An optional audit with `--swap-args` reports
swaps of symmetric inputs, including the two dependency timestamps. These
survivors still count in the audit.
