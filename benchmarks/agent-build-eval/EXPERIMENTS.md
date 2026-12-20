# Agent benchmark experiment log

The [original pilots](RESULTS.md) remain the baseline. A success requires a strict Axiom build and all behavioral cases at each of three stages. The [comparison command](README.md#compare-a-change-with-the-original-pilot) reports costs across every trial. Verification evidence, contract review and delivery have separate outcomes.

## Review 1 · 18 December 2026 · GPT-6 Luna · sessions · Axiom 0.9.1

Five trials per configuration use one repair after each failed build or public example. No hidden feedback enters the prompts. The full and short runs share a compiler, syntax reminder, task and repair feedback format. The short reference also changes the example and guidance, so this measures the whole reference change. The fixed interface arm uses the short reference. Runs overlap in time. The original pilot has a different compiler, reference and repair format.

| Configuration | Complete trials | Stages passed | First pass | Lost builds after a pass | Input tokens | Output tokens | Seconds |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original pilot | 0/5 | 1/15 | 0 | 1/1 | 480,809 | 22,392 | 502 |
| Full reference control | 0/5 | 2/15 | 0 | 2/2 | 492,943 | 24,366 | 529 |
| Short reference | 0/5 | 4/15 | 1 | 3/4 | 422,711 | 29,278 | 619 |
| Short with fixed interface | 0/5 | 1/15 | 0 | 1/1 | 438,251 | 27,299 | 585 |

Tokens and seconds are totals for each group of five. Cost per completed trial is undefined throughout. More early passes create more opportunities to lose a build. The comparison flags both full and short runs for review on raw losses. [Stage results](results/luna-stages.csv) and [all submitted attempts](results/luna-attempts.csv) retain the source hashes.

### 1. Guidance

**Hypothesis.** A [short, worked reference](short-reference.txt) reduces syntax failures and context cost. Parse failures fall from 17/30 to 12/29 attempts. Input drops 14%, output rises 20% and elapsed model plus public-check time rises 17%. Four passing stages leave zero complete trials. Keep the short reference optional.

### 2. Interface generation

**Hypothesis.** Supplying the exact declaration prevents transcription errors. The count of wrong closing angle brackets falls from four in the short arm to zero. Total parse failures rise to 17/30. Other errors include using an if statement as an expression and placing a connective outside the contract. Keep the option experimental. Avoid adding a spelling exception for each symptom.

### 3. Verifier semantics

**Hypothesis.** Distinct solver handles prevent valid comparisons between a lookup and a constructed option. A reduced example returning `Some(x)` fails to prove `result == Some(x)`. The verifier now compares tags and the payload when present for integer, Boolean, string and byte-string options. Negative tests reject mismatched tags and values. Nested and aggregate payloads are outside this change.

The same 89 submissions, including repairs, yield **7 passes before and 22 after**. All seven prior passes remain. The 15 recovered attempts represent 12 distinct source files. The full, short and fixed groups move from 2 to 6, 4 to 13 and 1 to 3 respectively. These are frozen attempts with the original repair histories. They cannot predict how a new trial develops.

### Recurring causes and decision

Syntax diagnostics group together copying, grammar and contract composition. Removing one repeated error leaves other failures. Reducing a proof failure to a single constructor exposes a reusable compiler fix across map and list lookups.

Of 24 strict replay passes, two fail hidden behavior. For ready server 1, session B in status 2 and event 10, the correct result is accepted with status 3. One submission rejects this event. Another explicitly specifies and implements status 5, opening both activities. It kills 49/50 mutants while failing 34 hidden tests. The survivor concerns key length. The test suite independently checks each activity flag and preservation of the other flag.

Keep the verifier correction. Leave both generation options off by default. Next, measure fresh trials on the corrected compiler with the same control before changing guidance again. Test whether independent properties supplied equally to each language prevent correlated mistakes in code and contracts. Revisit the categories after three more experiments, or earlier on recurrence.

### Evidence

The original three arms use compiler SHA-256 `a096cb9c05c38d03b06fd9210e637e152094479c82edd42b8264dcab40a7b6c2`. Replay uses `5bf758c5e9666139fc15717fe06ec4f19c1f0811b2330a8f81939d26c5355a5f`. Reference hashes are `c3456b4f5caa74ecaf16098a5c63326c8004d3a014065660dec2186b3cc6f42b` and `994fdc6df44eee715e55fe2e166ca490e256fdf49e872aa1f1b0ba6404a6de01` for full and short. All 89 requests match saved prompts, sources and usage records.

The [compatibility JSON](results/luna-review.json) contains 25 flagged comparisons across original attempts and replay, including repeated sources. No changes to product specifications are approved. Sixteen replay audits have survivors. Eight have clean reports. The remaining 65 attempts fail strict checks. Invalid audit output and verification failures never establish success.

## Review 2 · 18 December 2026 · follow-up runs and diagnostic changes

### 4. Fresh session trials with the option equality correction

The [Luna control](results/luna-corrected.csv) uses the full reference and the replay compiler from review 1. Across five trials, seven of 15 stages pass, compared with two on the full-reference control and one in the frozen pilot. All seven need a repair. One of six changes following a pass loses the build. Three other submissions pass strict verification and public examples but fail hidden activity transitions. No trial passes all three stages. One correct final stage cannot repair earlier losses in the trial score.

All 28 completed calls together use 458,197 input tokens and 24,119 output tokens. The run resumes after a quota interruption using the same saved reference and compiler. The 772 seconds exclude interrupted calls and idle time. The [eight flagged comparisons](results/luna-corrected-review.json) are experimental contract changes. They have no approval.

### 5. Grok's follow-up run

The [Grok goals run](results/grok-goals.csv) uses Grok 4.7 Build Fast at low effort with the same tasks and a different Axiom 0.9.1 binary and reference. Each row covers five trials. Output counts include repairs.

| Task and run | First pass / 15 | After repair / 15 | All stages / 5 | Total output tokens |
| --- | ---: | ---: | ---: | ---: |
| Sessions, pilot | 10 | 14 | 4 | 141,244 |
| Sessions, goals | 13 | 14 | 4 | 118,659 |
| Money, pilot | 10 | 11 | 2 | 639,923 |
| Money, goals | 9 | 10 | 0 | 879,594 |

The goals run changes syntax hints, option equality, loop termination, proof diagnostics and guidance together. Session costs improve while money costs rise. All five final money stages fail to build, with five compiler timeouts across the ten attempts at that stage. A separate interrupted provider request is retried. The comparison provides no causal estimate for any individual feature.

All 38 completed responses match the saved prompts, extracted code and usage. Independent regrading reproduces every recorded status, score and first failure with the compiler found in the workspace, SHA-256 `c081a07c069365f1c62c9f2bc42d47ec20578888b1cdeb3f226a9056e7406d3f`. The original runner does not record a binary hash. The saved reference has SHA-256 `aeb6549617226a42e1ac0286abffdad746abeaf469ba9268d393807304b41134`.

Of the 24 strict passes, 15 have clean audits, eight have surviving mutations and one has an inconclusive mutant. Five checks and their audits time out at 120 seconds. The remaining nine checks reject the source. The [Grok goals compatibility JSON](results/grok-goals-review.json) records 23 comparisons requiring review. All are experimental and unapproved.

### 6. Controlled review of the verifier

The [three-compiler replay](results/goal-replay.csv) checks the 89 frozen Luna attempts from review 1 with the option equality compiler, Grok's workspace compiler and the reviewed build. SHA-256 for the reviewed Axiom 0.9.1 binary is `c379f8f7ef4bb3afb077f3447a32fac80144b0d1c0eea1f27fe674a51d6eba83`. This measures strict check output only.

| Compiler | Strict passes | Failed proof obligations | Unknown | Full JSON bytes |
| --- | ---: | ---: | ---: | ---: |
| Option equality control | 24 | 17 | 0 | 153,105 |
| Grok workspace | 24 | 27 | 0 | 144,860 |
| Reviewed compiler | 24 | 17 | 0 | 127,367 |

All exit codes agree. Five files account for the inflated failure count. One failed conjunction alone appears as seven failed proofs. Independent queries can produce unrelated counterexamples for its clauses. The reviewed compiler uses one model and reports the first false clause in evaluation order. It retains the original typed expression tree and short-circuit assumptions. Missing type information and malformed solver answers produce errors. The byte reduction does not measure the cost of a future repair.

**Decision.** Retain the focused messages, syntax hints and loop exit rule with the corrections. A sequential loop path can finish without decreasing its metric when the next condition is false. Continuing paths still require a decrease. Rechecking an executable condition as a specification incorrectly rejects floating-point comparisons. Regression tests cover this case, stalled bodies, failing predicates and missing evidence.

**Recurring cause.** All three fresh Luna hidden failures involve opening an activity. A model can make the same mistake in its code and its postcondition. The independent flag check in review 1 detects this class of error. The next controlled change should expose an independently authored property for activity independence to every language while reserving new cases for evaluation. Keep the original test vectors frozen. Compare full trials first, then cost per complete success.

## Review 3 · 18 December 2026 · accuracy before cost

The decision measure is the number of trials that pass **all three stages**. The leading frozen GPT-6 Luna sessions result is Rust with 5/5. Token and time measurements cannot compensate for a failed trial. This is a development experiment on known failures.

| Sessions, five trials per row | Original public examples | With activity property | Stages passing with property |
| --- | ---: | ---: | ---: |
| Rust | 5 | 5 | 15/15 |
| Python | 2 | 3 | 13/15 |
| TypeScript | 2 | 3 | 11/15 |
| Axiom with requested contracts | 0 | 1 | 8/15 |
| Axiom with optional contracts | 0 | 2 | 12/15 |

### 7. Separate authoring contracts from delivering behavior

The optional arm removes one sentence asking the model to write postconditions. All Axiom trials use the same source reference, syntax reminder and Axiom 0.9.1 option equality compiler from review 1. The optional arm is a fresh sample. It delivers nine stages against seven for the corrected control. Neither finishes any trials on the original examples. Removing the prompt instruction alone does not solve the correctness problem.

### 8. Independent activity feedback

The new public property models terminal and preview as independent flags. Sixteen probes exercise every open and close request from each authenticated status with a new identifier. These probes are separate from the hidden transition table. All 8,146 hidden stage-three cases remain unchanged.

The experiment reuses earlier stages and initial stage-three submissions, and regrades the final stage. Existing repairs are reused when their feedback is unchanged. Only newly eligible repairs consume another call. No stage gets more than one repair. The probe catches all three original Luna Axiom hidden failures. One has already used its repair. Of the remaining two, one repair passes and one fails proof. This changes completion from 0/5 to 1/5. The same feedback also helps Python and TypeScript.

### 9. Combining both changes

Four optional-contract submissions receive new feedback. Three repairs pass the entire final suite. One of the three has already failed stage one. This leaves **2/5 complete trials**. Of the three remaining trial failures, two are syntax errors after repair, a trailing semicolon after a block and a mismatched map delimiter. The other incorrectly handles duplicate activities. All 18 strict passes in this arm omit a postcondition on `step`. The audit has no mutants for those submissions. These are behavioral results with limited formal assurance.

**Decision.** Accuracy remains below the leading peer. Keep the original defaults. Independent feedback improves repairs across languages, so this experiment does not establish a language advantage. The next test should target whether agents can produce syntactically valid edits without consuming a semantic repair. Confirm on unseen tasks with independent properties defined before generation. Preserve strict proof requirements and measure public contract coverage separately.

[Stage data](results/activity-stages.csv) and [stage-three attempts](results/activity-attempts.csv) include shared histories, so rows across arms are correlated. All prompts, responses, source extractions and usage records match. The [eight flagged compatibility comparisons](results/activity-review.json) in the requested-contract arm are experimental and unapproved. The optional arms have no flagged comparisons.

## Review 4 · 18 December 2026 · saving the repair turn for behavior

Axiom 0.9.1 debug binary SHA-256 `3fa38551d7b7b69da0c01dae94b096818e2654f56805e27b6d5803c7480762cf`. Both fresh GPT-6 Luna sessions runs use the review 3 reference, public activity checks and one model repair per stage. The frozen baseline stays unchanged.

| Contracts | Mechanical syntax edits | Complete trials | Stages passing | First response passing after edits |
| --- | --- | ---: | ---: | ---: |
| Requested | Off, review 3 | 1/5 | 8/15 | — |
| Requested | On | 2/5 | 11/15 | 5/15 |
| Optional | Off, review 3 | 2/5 | 12/15 | — |
| Optional | On | 4/5 | 14/15 | 11/15 |

**Replay.** On copies of 27 saved optional-contract submissions, the fixer changes nine. Seven pass their stage and two still fail behavior. Both syntax errors that blocked final submissions disappear. One corrected program still fails 67 of 8,146 hidden cases. Replay does not add trials.

**Fresh runs.** The fixer edits six of 19 optional drafts. All 19 pass strict checking but omit postconditions on `step` and yield no audit mutants. The one failed trial repeats byte-identical source after activity feedback and misses 68 hidden cases. These passes measure tested behavior only.

With requested contracts the fixer edits eight of 25 drafts. Eight submissions fail proof, four fail parsing and one has a contradictory specification. Two stage-two repairs still fail proof and one still fails parsing. The audit reports 65 surviving mutations across eight submissions, including flipped event checks and a changed acceptance flag. This count includes repeated code across stages. Five [compatibility reports](results/syntax-review.json) require review and remain unapproved. Keep generated submissions frozen.

**Decision.** Keep syntax repair opt-in. Fresh samples and other compiler changes prevent attributing the entire difference to the fixer. The leading peer remains Rust at 5/5. Test independently specified transition rules next. Freeze the obligations before generation, give every language the same public rules and check Axiom implementations against the fixed contracts. Track full-trial correctness, proof coverage and mutation survivors separately. Repeat on an unseen task before drawing conclusions about language choice.

[Replay](results/syntax-replay.csv) · [Fresh stages](results/syntax-stages.csv) · [Drafts and audit counts](results/syntax-attempts.csv)

## Review 5 · 19 December 2026 · fixed public contracts

Axiom 0.9.1 debug binary SHA-256 `f8e436407e30bbfca09d26421c78772bb237b8a5220450a0fd5049de990da49d`, Z3 5.5.0. Each language receives the same public transition table and examples. Axiom receives a fixed function declaration and postconditions from the runner and the agent supplies the body. Other languages supply the full function. These results compare workflows. Hand-authoring rules has a cost outside the model token counts. The frozen baseline stays unchanged.

### Replay and verifier finding

On the nine saved final-stage attempts from review 4, an initial 16-clause activity check rejects a correct implementation using a match binding. A temporary symbol loses its relationship to the payload after the arm's assumptions expire. Retaining the payload projection in the expression restores that proof while preserving all five rejections. With cumulative contracts for all three stages, 14 of 19 saved attempts prove and the same five fail as in the behavioral suite. Two stage-one submissions include extra operations outside the introduced event set. Their mutations survive. This replay measures detection on known programs.

### Fresh GPT-6 Luna sessions trials

| Workflow | First responses passing | Stages after repairs | Complete trials |
| --- | ---: | ---: | ---: |
| Rust | 14/15 | 15/15 | 5/5 |
| Python | 14/15 | 14/15 | 4/5 |
| Axiom with standard diagnostics | 9/15 | 13/15 | 3/5 |
| TypeScript | 9/15 | 10/15 | 2/5 |
| Axiom with activity feedback from failed clauses | 9/15 | 14/15 | 4/5 |

All five Axiom stage-three drafts fail proof. Some combine starting statuses that need distinct outputs. The final row reuses all earlier submissions and the same five failed drafts. It replaces their one repair each, listing all transitions for events implicated by the verifier. It fixes trials 4 and 5 but loses trial 2. Sampling variability and feedback selection on known failures limit this comparison. No agent sees hidden results. Both Axiom variants use syntax repair.

The successful Axiom stages pass strict verification against 12, 18 and 30 cumulative clauses and all public and hidden cases. This matches the 4/5 behavioral result with optional contracts while adding proof obligations. No specification comparison requires approval. The audit still reports survivors on four standard and five revised submissions. These change the nonempty-key check on operations that already need a present ID. Reachable maps contain only nonempty keys. The audit remains nonzero, and rejected drafts stay rejected.

### Unseen cache task

Two trials per language per model, GPT-6 Luna and GPT-6.3 Astra. All four languages complete 2/2 under each model. One Luna Axiom submission needs a syntax repair. All other stages pass on the first response. The final stage has 2,592 hidden cases, including boundary ages and unordered thresholds. One stage-one Axiom audit has four survivors in duplicate branches and code for modes outside that stage's domain. This small task has a ceiling effect.

### Decision

Keep the experiment opt-in. The evidence supports independent contracts as a way to detect wrong implementations. Session first-pass accuracy remains the largest gap. Test a general way to show which return violates each rule on another unseen component before specializing the language for transitions. A diagnostic-only Axiom 0.9.1 build (`35a19b86771c07016474a51a7d1bd57a0957f394de6efc6ab2775758194c5e5d`) identifies the return alongside the clause. Rechecking all 55 Axiom attempt records, including shared histories, preserves every proof count and verdict. All 53 postcondition errors identify return lines. The generation trials do not measure this diagnostic change.

[Replay](results/rules-replay.csv) · [All stages](results/rules-stages.csv) · [Axiom attempts](results/rules-attempts.csv)

## Review 6 · 19 December 2026 · expressing transitions

Does a new language construct improve first-attempt accuracy beyond a concrete instruction? Five GPT-6 Luna session histories reuse the fixed contracts and stage-one and stage-two submissions from review 5. The same five histories feed both stage-three generation arms. Each receives an unrelated example, one row or branch per accepted pair, and a suggestion to match the map lookup. The public rules, independent hidden cases, syntax repair setting and repair limit stay fixed.

| Axiom workflow | Stage three first response | First responses across stages | Complete trials |
| --- | ---: | ---: | ---: |
| Review 5 standard diagnostics, no extra guidance | 0/5 | 9/15 | 3/5 |
| Pair match, original verifier | 3/5 | 12/15 | 3/5 |
| Same pair drafts, corrected verifier | 5/5 | 14/15 | 5/5 |
| Ordinary if branches, corrected verifier | 5/5 | 14/15 | 5/5 |

The initial Axiom 0.9.1 debug build has SHA-256 `65b438cb718c2888a317b75a11c8207f3e684eeeee6d0617073bc6f3f5a625b5`. Two valid programs return inside a conditional in a Some arm. At the final fallback the verifier loses the condition under which the arm reaches its end. Axiom 0.9.1 build `54f5272d268928fffeeaac1fb81aa8660e4cc0c188df2e522a29bba368e7c09d` retains the disjunction of continuing paths. The replay uses byte-identical first responses and excludes the two unnecessary repairs. All five original unguided stage-three submissions still fail proof under this build. The replay uses a compiler change informed by two of the test programs, so it needs confirmation on unseen tasks.

First-response results include automatic syntax edits. One conditional draft needs removal of `mut`. No pair draft needs a stage-three syntax edit. For each corrected arm all five final programs pass strict checks and 8,146 hidden cases apiece. Each arm shares one rejected initial stage-one draft. The mutation audit remains nonzero. Five submissions in each arm have surviving changes to the nonempty key guard on operations requiring a present key (13 pair mutations and 11 conditional mutations). Reachable maps exclude empty keys. No compatibility comparison requests approval.

**Decision.** Pair matching rejects duplicate pairs and requires a fallback. Ordinary branches with equally explicit guidance achieve the same accuracy here. The five stage-three responses use 3,400 output tokens with pair syntax and 3,359 with conditionals. Keep both available. Prioritize making the one-case-per-outcome instruction reusable and test it on unseen transitions before extending the syntax. This experiment does not establish general parity or superiority.

[Stage data](results/pair-match-stages.csv) · [Proof and audit records](results/pair-match-attempts.csv)

## Review 7 · 19 December 2026 · inventory conservation

**Transfer to a new component.** Axiom 0.9.1 debug build `54f5272d268928fffeeaac1fb81aa8660e4cc0c188df2e522a29bba368e7c09d`, Z3 5.5.0. The public requirements and fixed postconditions for the warehouse are written before generation. A separate ledger tests every valid balance triple, introduced event, slot and quantity. A reference implementation passes all 34,800 cases including the three public examples. Strict verification succeeds and the audit kills 50 of 50 generated mutations.

One GPT-6 Luna pilot per language completes all three stages. Python and Rust pass all three on the first response, TypeScript two and Axiom one. TypeScript fails the public replacement example and repairs it. Axiom's first draft counts a reservation against total capacity twice. Its stage-three draft permits a replacement above the order limit. The verifier catches both and Luna repairs both. The three accepted Axiom submissions kill 133 of 133 generated mutations combined. The two rejected drafts remain failed evidence. The pilot establishes that the harness works and does not support a language ranking.

**Root cause review.** The contract experiments, pair matching and warehouse pilot all involve translating rules into branches. The session failures combine inputs with different outcomes. Inventory failures misapply limits, even in syntactically valid code. A useful test is whether a short explanation of the quantity being conserved improves first-response correctness without adding syntax. Compare fresh trials with identical fixed contracts, reference, solver, syntax repair and one model repair per stage, varying only the appended guidance. Keep the exploratory pilot separate.

| Fresh Luna inventory trials | First-response stages | Stages after repairs | Complete trials |
| --- | ---: | ---: | ---: |
| Standard reference | 8/9 | 9/9 | 3/3 |
| Appended balance guidance | 5/9 | 7/9 | 2/3 |

The extra guidance stays out of the default reference. Three trials per arm give little precision. One guided run rejects valid cancellations by counting the transferred quantity twice. The error persists after repair and propagates into the next stage. Four accepted submissions in the guided arm have five surviving mutations in total. Changing an extra slot check from at most 3 to below 3 makes no difference because slot 3 is already invalid for every event. The audit still reports survivors.

**Feedback experiment.** The benchmark's eight-binding limit keeps only two of six arguments in all 14 displayed counterexamples from nine rejected drafts. Prioritizing public argument names retains all six in every case. For a paired comparison, reuse the seven failed first drafts that received repairs, preserve all earlier history and replace just the feedback ordering. Each replacement gets one attempt. The original three runs and their grades remain frozen. Replacement attempts are independent repair measurements, so a later stage retains its original history even when a different earlier repair succeeds.

[Stage results](results/inventory-stages.csv) · [Axiom evidence](results/inventory-attempts.csv) · [Counterexample coverage](results/inventory-feedback.csv)

**Decision.** [Input-first repairs](results/inventory-repairs.csv) pass 4/7 compared with 5/7 originally. Both earlier failures persist, and the pilot's initial reservation draft loses its successful repair. The one surviving mutation in a successful replacement again changes a redundant slot guard. No specification comparison requires approval. The sample is small and model responses vary. Keep input-first feedback opt-in. Showing more relevant values alone does not demonstrate more reliable repair. A follow-up should check whether agents can interpret a concrete failing request alongside the expected and actual balances without any hidden-test disclosure.

## Review 8 · 19 December 2026 · cache evolution and transfer

The [four-ticket pilot and independent Opus review](LRU_PILOT.md) cover a new reference implementation. First-response performance differs between models. Mutable Rust bindings reverse a misleading result, a repeated TypeScript key failure survives four revisions, and the initial Axiom clauses permit delayed eviction. The stronger eviction clause detects two planted defects on replay. A separate comparison contains four fresh responses. Keep the pilot, replays and fresh controls separate. Measure prevention of order corruption before adding specialized syntax.

## Review 9 · 19 December 2026 · collections and algorithm transfer

**Category and hypothesis.** A verified operation for stable removal should eliminate manual loop reasoning. An independently drafted interval task tests whether models can use the language away from transition-heavy benchmarks.

**Evidence.** The [order and interval probes](TRANSFER.md) show that a general list primitive replaces three additional invariants for one helper. Axiom gets zero of four interval drafts through parsing even after submission wrapper correction. All twelve peer drafts pass after the same diagnostic treatment. Two fresh syntax reminders produce no successful Axiom submission. The author control passes every behavioral case while admitting an incorrect boundary through its original contract.

**Reviews 7–9 together.** Inventory feedback, cache verification and interval merging expose two recurring problems. Agents struggle to construct a valid program from low-level loops and unfamiliar binding rules. Even a valid proof can omit the relationship the caller needs. The cache eviction check and interval policy check both improve when the contract covers the observable decision. The policy flag mutation shows the cost of leaving the caller free to select the wrong rule.

**Decision.** Keep the generic removal operation with independent runtime and negative proof tests. Defer further domain syntax. Compare a compiler-guided editing loop with ordinary public diagnostics on fresh, independently authored algorithms. Measure parse, type, proof and hidden behavior separately under equal repair budgets. Include an ordinary helper arm and test whether the caller's result satisfies the intended property. Keep this interval pilot out of confirmation.

## Review 10 · 20 December 2026 · inference and loop proofs

**Hypothesis.** Initializer-based inference, structured editing and verified loop bounds can reduce the amount of syntax and proof work an agent must supply. The [sequence probe](SEQUENCE.md) separates fresh submissions, development replays and compiler rechecks.

**Evidence.** The ordinary body and four-section template each deliver 1/4 within one repair on fresh runs. A fixed bound proposal transfers to one first submission on a second task. A separate verifier change preserves entry values on skipped loops. Combined replay of ordinary bodies reaches 4/4 within the original response budget. Incorrect comparisons survive mutation testing. The prompt gives the verifier a broader input domain than the behavioral cases.

**Root cause and decision.** The agent can implement the intended counter correctly while omitting a relationship needed to prove its safety. Extra syntax markers also add failure paths. Retain unambiguous local inference, the skipped-loop reasoning and opt-in checked bound proposals. Keep ordinary bodies as the default. Freeze the assisted pipeline before new evaluation, use a fresh task outside counting, and measure behavioral specification coverage separately. Do not promote the replay scores into the live baseline.

## Review 11 · 20 December 2026 · transfer outside counting

**Hypothesis.** The frozen compiler and proof assistance may let agents deliver a lookahead algorithm with the same reliability as mainstream languages. The [next-greater-value probe](SEQUENCE.md#held-out-task--next-greater-value) uses one new history per model and interface.

**Evidence.** All six peer first responses pass. All four Axiom first responses fail. The template delivers 2/2 after a public repair and ordinary bodies deliver 1/2. A verified draft selected the smallest greater value, which violated the first-match requirement. All three successful Axiom drafts admit a mutation that counts ties. No counter bound was used.

**Decision.** Preserve the checkpoint and keep the score separate from replays. Treat this as development work. Axiom still requires more repair on this sample. Continue measuring how well specifications distinguish plausible wrong answers, and retain private behavioral checks even for programs that prove.

## Review 12 · 20 December 2026 · first-response failure analysis

**Hypothesis.** Mechanical syntax repair and verified loop bounds can recover useful drafts while preserving the original proof obligations. [First-response analysis](FIRST_ATTEMPT.md) separates original grades, diagnostic replays and a fresh median-filter study.

**Reviews 10–12 together.** Nine of 16 Axiom drafts stop at parsing or typing, four at proof and one at public behavior. The other two pass. On 12 development drafts the combined assistance recovers seven additional successes. On four fresh median-filter drafts it recovers zero. The examples reveal recurring friction when models express conditional values and when loop proofs require relations between variables. A correct algorithm still needs behavioral clauses strong enough to constrain the choices that matter.

**Decision.** Keep the fixer opt-in. Retain ordinary bodies as the default and investigate conditional expressions as a general language feature. Compare against the same task with a statement-based example, track first-response accuracy separately from assisted results and require negative checks for lazy branches. Keep held-out examples independent of the syntax design.
