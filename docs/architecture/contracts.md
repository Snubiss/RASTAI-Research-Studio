# Rastai Research Studio: Shared Contracts

**Status:** v1.2, 2026-10-11. Pre-build. Built on spec v5.4 (`docs/spec/rastai_spec_v5.md`), the spike (`spike/README.md`) and the owner decisions of 2026-10-10 and 2026-10-11. v1.1 was the M1-01 reconcile; v1.2 adds the naming and schema checks to M1 and records the owner approvals of 2026-10-11.

This file holds the shared names for every other design doc: crates, packages, processes, protobuf services, documents, commands, events, tables, states, error codes, settings and the code-level names that cross a crate, package or process boundary. Layout docs, flow docs, ADRs and the implementation plan use these names exactly. **Since v1.1 this is the only list of names:** the layout and flow docs no longer keep "New names" sections. If a name you need isn't here, add it here:
- **A wire, document or command shape** (a proto message, a document field, a command's arguments or result, an event payload, a catalog error code) lands here first, in its own contract PR, before any code uses it (spec §29: contracts land first).
- **Any other new name** (a function, a file, a constant, a table column) is added here in the same PR as the code that introduces it.

**Since v1.2 `just check` enforces this** (12.6): `check-names` compares the names the code actually has (`schemas/names.json`, generated) with this file in both directions, and `check-schema-diff` refuses a change to a generated command or event schema that doesn't come with a change here.

Conventions in this file:
- `code` is a literal name, used exactly as written.
- "Phase 2" or "Phase 3" marks something designed now and built later. Everything else is in the prototype.
- **"(L2)"** marks a name designed now but built only after the core loop reaches L2 (ADR-0017). Build the minimal durable path first: event logs, reattach, atomic writes.
- "(M8)", "(M11)" and so on mark a name first built in that milestone (plan §2).
- **Milestone markers are read by `check-names`.** A name listed here but not yet in the code must carry one of these markers: `(M<n>)`, `(L2)`, `(Phase 2)` or `(Phase 3)`. A marker covers the name it follows, the table row it sits in, or the whole section when it is in the heading. In a cell that lists names (the columns of 8.2 and 8.3, the keys of 11.2, the names of 15.1–15.3) a marker covers only the name it follows, and one in that cell's notes covers nothing (12.6). When markers nest, the nearest one is the name's milestone: its own, then its row's, then its heading's (`plugin.list` (M1) / `plugin.permissions` (M8) in one cell). An unmarked name that the code doesn't have fails as stale (12.6).
- "(spike)" marks a decision that comes from a measured spike result.
- Spec section numbers are written as §n.

### Changes in v1.2

Items 1–10 owner-approved on 2026-10-11.

1. **`check-schema-diff` moves from Phase 2 into M1** (4, 12.6). Codegen writes `schemas/commands/` and the new `schemas/events/`; CI diffs them against the base branch. Every change needs a matching change to this file in the same PR. A breaking change to a `stable` command or event fails; `preview` items may break, with the contracts change.
2. **`check-names` in M1** (12.6, 15). A new codegen binary, `rastai-names-codegen`, writes `schemas/names.json` from the code: command ids, event types, error codes, `rastai.db` and `vault.db` tables and columns, settings keys, document schema ids, crate, package and module names, and CLI verbs. CI compares it with section 15 and the tables of sections 2.1–2.3, 5.2, 6, 7, 8, 10 and 11, both ways. Names here but not yet in code need a milestone marker (conventions above).
3. **Tables codegen reads live where codegen can reach them:** the core event-type table is `rastai_core::event_types::EVENT_TYPES` (file `rastai-core/src/event_types.rs`; it was internal to `rastai-server`), and the CLI's `ALIASES` and process-mode words are in `rastai-core`'s naming module. Table and column names come from the store's migration `.sql` files, read by `tools/codegen/src/sql_names.rs` (12.6), so `rastai-codegen` has no `rastai-store` dependency.
4. **Agent build protocol** (12.6): every build task's agent prompt carries this file, the generated schemas and the owning layout section; agents use only registered names; every PR gets a separate reviewer agent with a naming and schema lens; `just check` runs `check-names` and `check-schema-diff`. A task closes only after independent verification (plan definition of done).
5. **Section 15 is accepted.** The names v1.1 introduced are the owner's names, no longer provisional.
6. **Open questions 19–23** record the small contract gaps deliberately left to the tasks that build them, each with its owning backlog task (section 14).
7. **`node-over-ssh` runs nightly** in `nightly.yml`, not as a required PR job (15.9; confirms section 16 row 44).
8. **Theme token group key is `typography` everywhere**; no `type` group remains in any document, token file or example (5.2, 5.6, 15.11).
9. **Small fixes so `check-names` can read this file:** the desktop crate is named by its Cargo package, `rastai-desktop` (2.1, 15.1, 15.11); `apps/web` rows lead with `@rastai/web` (15.3); 8.2 and 8.3 list every column, and 8.3 gains the vault's `schema_migrations`; the `archive.objects` settings cell is valid markup (11.2).
10. **§27 approvals noted where this file lists them** (2.5): `@vitest/browser`, axe-core and the Tauri CLI as dev tooling, the Tauri updater plugin as foundation, MinIO as a test-only CI service, and named license entries in `deps/allowlist-python.json` for pillow (MIT-CMU/HPND) and torch (`Apache-2.0 WITH LLVM-exception`, owner approval of 2026-10-11, M1-04); a named license entry for numpy (`0BSD`) and NVIDIA's proprietary license on the CUDA runtime packages the PyTorch CUDA wheels depend on, downloaded by an explicit environment install and never bundled (owner approval of 2026-10-14, M2-15, spec v5.4.8); a named license entry for regex (`CNRI-Python`) as a dev-only, test-only dependency of the cpu environment, used only by the parity tests, never shipped and not imported by Rastai's own code (owner approval of 2026-12-18, M2-08, spec v5.4.10).

Every change after item 10 is in `docs/architecture/contracts-changes/`, one file per task named by its task id (for example `M1-25.md`), for the owner's review in its PR: each PR adds one new file for its own task (a task's later PR, such as its code after its contract PR, adds its entry at the end of that task's file) and never edits another task's file.

### Changes in v1.1

1. **Names merged.** Every "New names" list of the four layout docs, the four flow docs and plan §11 is folded in: wire additions (4.9), documents (5.2), commands (6.4–6.5), events (7.3), storage (8), settings (11.2), catalog codes (10.3) and code-level names (section 15). Names rejected in favour of an existing one are in 15.11.
2. **Conflicts settled.** Plan §10 rows 1–44 (38–44: votes, managed vLLM, the settings table, catalog collisions, when the safetensors header check lands, sessions across a restart, `node-over-ssh`) and two more contradictions (branch-pick rows, where the analysis math lives) each have one answer (section 16).
3. **Spec v5.4.** UI transport is Connect (§16); settings live in files only (§19); generated Python types are plain dataclasses (§20); an in-house JSON-lines logger in `rastai-diag` (§25); first-party plugins in `plugins/` (§29). The §27 additions are approved, each behind one wrapper file (2.5).
4. **Sign-in (ADR-0034, accepted).** One-time login codes for an HttpOnly cookie; **sessions are bound to the origin that redeemed the code**; a cookie request without Origin passes only for GET/HEAD with `Sec-Fetch-Site` `same-origin` or `none`; every other cookie request also carries the per-session key `Rastai-Session-Key`; any loopback Host on any port; a too-open `owner.token` refuses the start; `Register` before `Hello` on reattach (3.2, 3.3).
5. **`unsafe`** is allowed for one `statvfs` call in `crates/rastai-store/src/disk_space.rs` only (ADR-0033).
6. **Fewer in-house parsers.** `miniz_oxide` (behind `zip/inflate.rs`) and `torchvision.io.decode_image` (behind `rastai_data/image_decode.py`) replace the in-house DEFLATE and PNG/JPEG decoders. Every remaining in-house parser of untrusted input has a fuzz target: 17 Rust targets, plus seeded mutation tests for the Python and JavaScript parsers (12.5, ADR-0037).
7. **Long-term archive (ADR-0035, M11).** Optional one-way replication to the owner's MySQL or MariaDB: crate `rastai-archive`, `archive.*` commands and events, settings section `archive`, keychain accounts, source ids, `archive_cursors` and `runs.archive_state`, the `vault_changes` outbox, the archive tables (8.7), the `MysqlConnection` type, the MySQL dataset reader and error range `RRS-S5xxx`.
8. **Plain JavaScript frontend (ADR-0036).** All hand-written frontend, plugin-UI and SDK code is JavaScript ES modules with React and JSX, typed with short JSDoc and checked by `tsc --noEmit` in checkJs mode at dev time only. "TS packages" are now JS packages; `tsconfig` is `jsconfig`; `.ts`/`.tsx` are `.js`/`.jsx` (12.4).
9. **Theme token contract** (5.6): fixed role keys, `--rr-*` CSS variables as the public surface, the full `rastai.theme/1` row, `canvasColors`, `setColors`, locked security-UI tokens no theme can change, `ui.theme` `system`, `ui.density`.
10. **Capabilities** for every manifest contribution key, including `icon_sets`, `locales`, `macros` and `chat_templates` (5.5).
11. **Stability** (`preview`, `stable`, `deprecated`) on every command and event type; all `preview` until Phase 2 (4.2, 4.3).
12. **`CommandExecutor`**, satisfied by `DaemonClient` and `PluginHost`; generated typed wrappers take it; the client takes a cookie or bearer credential (12.4).
13. **`apps/web` holds no domain logic** (2.4 rule 9).
14. **Out of the prototype:** the managed vLLM engine (an external vLLM is reached through `OpenAiAdapter`). **Votes** are a project document, `evals/votes.rrsdata`. **Settings** are never stored in `rastai.db`.
15. **One owner per algorithm:** safetensors header validation in `rastai-formats` (Python calls the wheel), layer placement planned only in Rust, one golden fixture per op for Rust live stats and the Python compiler (2.4 rule 10).
16. **User namespaces:** the `.deb` ships an AppArmor profile; without namespaces, trusted first-party modules run without the network namespace and warn, and only third-party modules without network permission are refused (8.8).
17. **(L2) tags** on daily database snapshots and salvage, the node update watchdog, plugin-data downgrade guards, crash-report rate limits and handler deliveries beyond Evaluation auto-run.
18. **Catalog:** collisions resolved (10.2); every code the docs assign is listed (10.3); new ranges `RRS-S5xxx` (archive) and `RRS-D4xxx` (run-log import).
19. **Open questions:** decided rows removed (section 14).
20. **Review fixes in the same wave:** the theme token group is `typography`, not `type` (5.2); argument fields marked `content` are redacted from the journal like `secret` ones (5.1, 6.5); vault-class blobs follow the conversation opt-in and are listed in `vault_blob_links` (8.7); `delete` outbox rows are recorded while the archive is disabled (8.3); a project's data policy lives only in its `settings.json` (11.1); the MySQL reader's credential arrives in `RASTAI_SOURCE_SECRET`, and its host list is a permission, not a network sandbox (3.2, 8.7); `GetSecret` has fields (4.9); `RRS-E3003`, `RRS-D1004` and `RRS-D3005`–`D3009` are assigned (10.3); the archive-path and node-layout code names are in 15.1.

---

## 1. Repository Tree

This extends spec §29. It shows the top level and the second level. Generated code is checked in and marked; CI fails if regenerating it changes anything.

```
RASTAI/
  CLAUDE.md                  architecture map, hard rules, the owner's code style (§29)
  README.md  LICENSE  NOTICE  DCO  CONTRIBUTING.md  SECURITY.md  TRADEMARKS.md (Phase 2, ADR-0018)
  justfile                   every build, test, codegen and release task goes through `just`
  Cargo.toml  Cargo.lock     Rust workspace: crates/*, the two rastai-formats binding crates, tools/codegen,
                             tests/crash, apps/desktop/src-tauri
  rust-toolchain.toml  rustfmt.toml  clippy.toml
  deny.toml                  cargo-deny: license allowlist, advisories, the §27 crate allowlist, one owning crate per library
  package.json  pnpm-workspace.yaml  pnpm-lock.yaml   JS workspace: apps/*, packages/*, plugins/*/ui
  jsconfig.base.json         checkJs settings for the dev-only checker; each JS package has a jsconfig.json extending it
  jsconfig.json              extends the base over the whole JS workspace: what `just check-js` checks
  vitest.config.js           the list of JS test files for `just test-js` (unit tests next to their source, in Node; `*.browser.test.jsx` in Chromium and WebKit)
  .prettierrc.json           prettier settings (dev tooling); ruff settings live in python/pyproject.toml
  .prettierignore            what prettier skips: prose (*.md, docs/), generated folders, spike/, build output
  .gitattributes             `* -text`: no end-of-line conversion, so every OS checks out the bytes git stores
  buf.yaml  buf.gen.yaml     protobuf lint, `buf breaking`, codegen for Rust, JS (protobuf-es, target js+dts) and Python
  .github/workflows/         ci.yml, nightly.yml, nightly-gpu.yml, release.yml (thin: each step calls a `just` recipe)

  proto/rastai/              the wire contracts (section 4)
    common/v1/               shared messages: Diagnostic, BlobRef, HardwareProfile, enums
    commands/v1/             CommandService (UI, CLI, MCP bridge -> daemon)
    events/v1/               EventService, EventRecord (event-log record), event payloads
    node/v1/                 NodeService, SandboxService (served by the node), NodeHubService (served by the daemon)
    worker/v1/               WorkerService (served by a Python job), WorkerHostService (served by the node)
    provider/v1/             ProviderService (compute-target provider processes, Phase 3)
  proto/third_party/         vendored subsets buf compiles but that aren't Rastai's wire: onnx/, tensorboard/, wandb/
                             (excluded from `buf breaking`)

  crates/                    Rust (section 2 has one row per crate)
    rastai-diag/             error and term catalog (generated tables), Diagnostic renderer, JSON-lines logger
    rastai-proto/            generated prost + tonic code from proto/ (never edited by hand)
    rastai-formats/          every document type, validation, migrations, safetensors, GGUF, zip; fuzz/;
                             bindings/wasm/ (crate rastai-formats-wasm), bindings/python/ (crate rastai-formats-python)
    rastai-core/             command registry, ids, principals, scopes, shared state enums, settings, paths
    rastai-plugin/           Rust plugin SDK (provider processes; later WASM)
    rastai-store/            rastai.db, vault.db, blob store, event-log reader/writer, SQLite writer threads; fuzz/
    rastai-transport/        local sockets, SSH (OpenSSH child process), HTTP client, (later) QUIC
    rastai-sandbox/          Docker/Podman HTTP API client, caps, labels, orphan cleanup, egress proxy; fuzz/
    rastai-gateway/          OpenAI/Anthropic endpoints, adapters, chat templates, tokenization, token logging; fuzz/
    rastai-mcp/              in-house MCP server and client (JSON-RPC), generated from the command registry; fuzz/
    rastai-node/             node agent: jobs, uv environments, VRAM leases, telemetry, hardware, downloads, llama-server; fuzz/
    rastai-archive/          optional long-term archive (M11): one-way MySQL/MariaDB replication, blob targets, prune, restore
    rastai-server/           daemon: HTTP API (Connect), scheduling, plugin host, import/export, ModelSpec analysis; fuzz/
    rastai-cli/              the `rastai` binary: CLI verbs, `serve`, `node serve`, `mcp`, `open`, `tunnel`

  python/                    Python 3.12 (uv workspace root: python/pyproject.toml)
    rastai/                  public SDK on PyPI: load(), observe(), log(), connect(); the public Python API for plugins
    rastai_formats/          PyO3 wheel (module rastai_formats._native) + generated dataclasses
    rastai_proto/            generated protobuf + grpcio code (never edited by hand)
    rastai_plugin/           Python plugin SDK: extension-point base classes, registry, host client
    rastai_worker/           job runtime: entry point, worker protocol server, event-log writer
    rastai_models/           ModelSpec compiler, blocks, model families, tensor I/O, KV cache, decoding, LoRA, placement (apply only)
    rastai_data/             task detection, converters, readers (JSONL, CSV, Parquet, image folders, MySQL), MinHash, leakage, PII
    rastai_lens/             observation readouts: logit lens, attention capture, entropy, SAE runtime, steering, live packets
    rastai_train/            trainer loop, checkpoint/resume, recipes (SFT, DPO, GRPO, GSPO, RM, PPO, LoRA, QLoRA, SAE, JEPA, ...)
    rastai_rl/               RL engine: rollout manager, group advantages, Harbor task importer
    envs/                    one uv project + uv.lock per backend: cpu/, cuda13/, cuda126/, rocm/ (mps/ later); environments.json;
                             tests/ (the cpu environment's smoke test)

  apps/
    web/                     the React app in plain JavaScript + JSX (all sections; served by the daemon, opened by Tauri or a browser)
    desktop/                 Tauri 2 shell: window, file associations, updater; runs `rastai open --print-url`
    viewer/                  static read-only viewer for .rrsreplay and .rrsmodel (no daemon, no install)

  packages/                  JavaScript packages (npm scope @rastai): ES modules, .js and .jsx, JSDoc types
    ui/                      @rastai/ui: the design system (§7), theme tokens
    proto/                   @rastai/proto: generated protobuf-es + connect-es code (.js + .d.ts)
    formats/                 @rastai/formats: generated document types + the rastai-formats WASM build
    catalog/                 @rastai/catalog: generated error and term catalog
    client/                  @rastai/client: thin daemon client (Connect transport, credentials, event subscription,
                             CommandExecutor and the generated typed command wrappers)
    canvas/                  @rastai/canvas: in-house WebGL2 graph renderer (Designer)
    viz/                     @rastai/viz: charts, vector-space view, 3D data-flow view
    plugin/                  @rastai/plugin: JS plugin SDK (sections, panels, iframe bridge); declarations generated for authors

  plugins/                   first-party plugins, built only on the public plugin API, shipped preinstalled
    psychology/              rastai-plugin.json, ui/ (@rastai/psychology-ui), python/ (rastai_psychology), catalog/, tests/
    evaluation/              rastai-plugin.json, ui/ (@rastai/eval-ui), python/ (rastai_eval), catalog/, tests/

  templates/                 declarative built-in content, loaded through the same paths as plugin contributions
    designs/                 TextCNN, Transformer (decoder/encoder/enc-dec), CNN, MLP, RNN/LSTM, ViT, JEPA (.rrsmodel)
    harnesses/               starter .rrsharness files
    evals/                   starter .rrseval suites, the fixed drift prompt set, the default anchor set
    projects/                starter .rrsproj folders
    tutorials/               built-in rastai.tutorial/1 documents (first-run.tutorial.json first); Phase 2,
                             plan §10 row 45
    plugins/                 `rastai plugin new` templates (UIs are .jsx): panel, section, converter, recipe,
                             designer-node, lens, metric, reward, adapter, importer, exporter, theme

  schemas/                   generated, checked in: one JSON Schema per document type and version, index.json,
                             commands/ (one per command's arguments and result), events/ (one per event type),
                             names.json (the names registry the code really has; 12.6)
  catalog/
    errors/                  one JSON file per error prefix: RRS-E.json, RRS-P.json, ... (section 10); README.md maps retired numbers
    terms/                   plain-English term definitions (the glossary the UI shows)
  fixtures/                  shared test inputs (12.5)
  tests/
    parity/                  model-family parity against HF transformers (fp32 + bf16)
    e2e/                     Playwright tests against the web build (*.spec.js)
    gpu/                     GPU-only tests (nightly on the self-hosted runner)
    crash/                   Rust crate rastai-crash-tests: the kill -9 matrix for daemon, node, jobs and the archiver
    loop/                    the full CPU loop in under 10 minutes (design -> train -> eval -> ONNX -> re-import)
    workspace/               smoke tests (vitest): checker settings, the pinned Node.js, the CI workflows
  tools/                     dev tooling only, never shipped
    codegen/                 Rust crate rastai-codegen (bins rastai-formats-codegen, rastai-catalog-codegen,
                             rastai-names-codegen); also runs buf
    checks/                  check-deps, check-unsafe, check-no-pickle, check-imports, check-generated, check-dco,
                             check-colors, check-no-typescript, check-fuzz-locks, check-names, check-schema-diff
    github/                  sync_backlog.py (labels, milestones and issues from docs/plan/backlog.json)
    ci/                      install-dev-tools (the pinned just, uv, Node.js, cargo-deny, buf and protoc plugins, and Playwright's browsers, for CI)
    fixtures/                render_chat_templates.py (regenerates chat-template goldens with HF transformers)
    bench/                   gateway-load/, tokenizer/
    release/                 packaging (AppImage, .deb), apparmor/ (the userns profile the .deb installs), version bumps
  deps/
    engines/                 llama-server.json (pinned build per backend, URL, SHA-256), uv.json (pinned uv)
    allowlist-python.json    Python packages allowed by §27, with versions and reasons
    allowlist-npm.json       npm packages allowed by §27, with versions and reasons
  docs/
    spec/                    the product and technical scope
    architecture/            README.md, contracts.md (this file), layout/, flows/
    adr/                     ADRs 0001–0040 (§30)
    design/                  ui-design.md (the UI design, version 1.0; proposals in its §10)
    plan/                    implementation plan, backlog.json
    security/                threat-model.md (M1-56)
    reference/               generated: commands, events, error catalog, extension points, settings
  spike/                     history: the spike's prototype code and results. Read-only. Nothing imports it.
```

Decisions in this tree:
- **First-party plugins live in `plugins/`** (spec v5.4 §29), not in `python/` or `apps/web/`. Each one is a complete plugin folder, packed into a `.rrsplugin` at build time and preinstalled from `<install prefix>/share/rastai/plugins/`. The Evaluation package keeps its name, `rastai_eval`, and lives in `plugins/evaluation/python/`.
- **`rastai_lens` stays in `python/`** as the core readout engine. The live panel must run inside the Inspectable runtime's decode step (fused logit lens, CUDA graph; spike), so readouts are a runtime feature exposed through the public API. The math of the offline analyses (probes, projections, model diff, SAE fit check, attribution graphs, routing stats) is in `rastai_lens` too; the Psychology plugin (`plugins/psychology/`) owns their commands, jobs and UI in `rastai_psychology` and calls `rastai.lens`.
- **Plugin SDKs sit next to their language peers:** `crates/rastai-plugin`, `packages/plugin` (`@rastai/plugin`), `python/rastai_plugin`.
- **Core sections** (Home, Inference, Training, Designer, Agent Gym, Data, Plugins, Remote, Settings) live in `apps/web/src/sections/<section>/`. Each has a `section.json` that uses the plugin manifest schema, and each imports only the public API (`@rastai/plugin`, `@rastai/ui`, `@rastai/canvas`, `@rastai/viz`). `tools/checks/check-imports` enforces this.
- **No TypeScript source.** Hand-written frontend code is `.js` and `.jsx` only. `.d.ts` files exist only in generated folders (`src/generated/`, including `packages/proto/src/generated/`, and `packages/catalog/`), are never edited by hand and are not reviewed. `tools/checks/check-no-typescript` fails on any other `.ts`, `.tsx` or `.d.ts` file (ADR-0036).
- **`spike/` stays as history.** Code is ported out of it, never imported. The port map:

| Spike file | Ported to |
|---|---|
| `spike/src/rastai_spike/gemma3.py` | `python/rastai_models`: `blocks/` (RMSNorm, attention, feed-forward, RoPE) + `caches/` (the KV cache, and the ring cache spike 02 asked for) + `families/gemma3.py` (HF config and name mapping) |
| `safetensors_reader.py`, `safetensors_writer.py` | Header validation: `crates/rastai-formats/src/safetensors/header_check.rs` (from `spike/bakeoff/rust/src/safetensors.rs`), the one owner, which Python calls through the wheel's `read_safetensors_header_length` and `check_safetensors_header`; the reader over a `ByteSource` is `reader.rs` (M2-13). Python keeps `python/rastai_models/io/safetensors_reader.py` (tensor bytes only, after the wheel accepted the header) and `safetensors_writer.py`. |
| `decoding.py` (`StaticDecoder`, lens modes) | `python/rastai_models/decoding.py` (static decode, CUDA graph, one capture stream per device); sessions, sampling and generation in sibling files |
| `lenses.py`, `sae.py` | `python/rastai_lens/` (`live_packet.py`, `logit_lens.py`, `attention.py`, `sae.py`) |
| `lora.py` | `python/rastai_models/lora.py` (LoRA is a ModelSpec node attribute) |
| `training.py` | `python/rastai_train/loop.py` + `recipes/sft.py` |
| `evaluation.py` | `plugins/evaluation/python/rastai_eval/metrics/` (`keyword.py`, `drift.py`) |
| `generation.py`, `hf_cache.py` | `python/rastai_models/` (used by the standalone SDK; jobs get resolved paths from the node) |
| `llama_server.py` | `crates/rastai-node/src/fast_runtime.rs` (the node manages llama-server) |
| `reporting.py` (`environment_fingerprint`) | `python/rastai_worker/hardware_fingerprint.py` |
| `bakeoff_fixtures.py`, `tokenizer_corpus.py` | `fixtures/safetensors/` (the 33-file corpus), `fixtures/tokenizer/` (the 162-case corpus) |
| `spike/bakeoff/rust/src/gateway.rs` | `crates/rastai-gateway` (endpoints, streaming) + `crates/rastai-store` (the one-writer-thread SQLite pattern) |
| `spike/canvas/canvas_test.js` | `packages/canvas` (graph renderer) + `packages/viz` (3D flow view). The spike's hard-coded `#101318` background is gone from renderer code; it seeds the built-in dark theme's `canvas_background` token (5.6). |

---

## 2. Component Inventory

"Process" is where the code runs. "Internal deps" lists everything it may import; anything not listed is forbidden. "External deps" come from the §27 allowlist (spec v5.4) only, each imported in one wrapper file (2.5).

### 2.1 Rust crates

| Crate | Purpose | Process | Internal deps | External deps (§27) |
|---|---|---|---|---|
| `rastai-diag` | Catalog tables (generated from `catalog/`), `Diagnostic` type, text renderer, JSON-lines logger (`init_logger`, `log_info`) | all Rust processes, WASM | none | serde, serde_json |
| `rastai-proto` | Generated protobuf messages and gRPC stubs (the stubs behind its `grpc` feature) | daemon, node, CLI, provider | none | prost, tonic (`grpc` feature only) |
| `rastai-formats` | Every document type: parse, validate (4 layers), migrate, write; safetensors reader/writer (the one header validator); GGUF header reader and writer; zip reader and writer; content hashing (the one BLAKE3 wrapper); CRC-32 table; type descriptions for codegen | daemon, node, CLI, browser (WASM), Python (PyO3) | `rastai-diag` | serde, serde_json, blake3, miniz_oxide |
| `rastai-formats-wasm` (M4) | `crates/rastai-formats/bindings/wasm/`: cdylib, plain string and byte functions for the browser | browser | `rastai-formats`, `rastai-diag` | wasm-bindgen |
| `rastai-formats-python` | `crates/rastai-formats/bindings/python/`: cdylib, module `rastai_formats._native` | Python | `rastai-formats`, `rastai-diag` | pyo3, serde_json |
| `rastai-core` | Command registry (`CommandRow` table + dispatch), ids, principals, scopes, shared state enums, settings resolution, paths, versions, protobuf JSON for wire types stored in documents (section 4) | daemon, node, CLI | `rastai-diag`, `rastai-formats`, `rastai-proto` | serde, serde_json |
| `rastai-plugin` (M8) | Rust plugin SDK: provider-process skeleton, manifest helpers | provider processes | `rastai-diag`, `rastai-formats`, `rastai-proto` | tokio, tonic |
| `rastai-store` | `rastai.db` and `vault.db` (one writer thread each), blob store, event-log reader/writer, migrations, rebuild, daemon lock, free disk space | daemon, node, CLI (offline rebuild) | `rastai-core`, `rastai-formats`, `rastai-proto`, `rastai-diag`; in its tests only, `rastai-codegen` (`sql_names.rs` against the real migrations, 12.6) | rusqlite, serde_json, prost, tokio (`sync` only), libc (one file, ADR-0033) |
| `rastai-transport` | Local IPC (Unix socket; named pipe later), SSH via the OpenSSH binary, HTTP(S) client, tonic channels over these, resumable transfers | daemon, node, CLI | `rastai-core`, `rastai-formats` (hashing), `rastai-proto`, `rastai-diag` | tokio, tonic, tower, hyper, hyper-util, rustls, tokio-rustls, webpki-roots |
| `rastai-sandbox` (M5) | Docker-API client over the engine socket: create, exec, pause, remove, caps, labels, orphan sweep; the HTTP CONNECT egress proxy | node | `rastai-core`, `rastai-proto`, `rastai-diag` | tokio, hyper, hyper-util, serde_json |
| `rastai-gateway` (M3) | OpenAI and Anthropic endpoints, adapters, chat templates, tokenization, token logging through a `LogSink` | daemon (user endpoints), node (rollout and judge gateway) | `rastai-core`, `rastai-formats`, `rastai-proto`, `rastai-transport`, `rastai-diag` | axum, tokio, tonic (node-runtime and daemon-forward adapters), tokenizers, minijinja, serde, serde_json |
| `rastai-mcp` | MCP server (tools generated from the command registry) and MCP client (harness tools) | daemon, CLI (`rastai mcp` stdio bridge), node (gym tools) | `rastai-core`, `rastai-formats`, `rastai-proto`, `rastai-transport`, `rastai-diag` | tokio, serde_json |
| `rastai-node` | Node agent: job supervisor, uv environments, VRAM leases, telemetry, hardware detection, HF downloads, transfers, llama-server management, NodeService server, the one Ed25519 wrapper | daemon (embedded node), `rastai node serve` | `rastai-core`, `rastai-formats`, `rastai-proto`, `rastai-store`, `rastai-transport`, `rastai-sandbox`, `rastai-gateway`, `rastai-mcp`, `rastai-diag` | tokio, tonic, ed25519-dalek |
| `rastai-archive` (M11) | Long-term archive (M11): one-way, idempotent replication of event records, index rows and blob metadata to MySQL or MariaDB; blob copies to archive targets; prune, restore, verify, purge (8.7) | daemon | `rastai-core`, `rastai-formats`, `rastai-proto`, `rastai-store`, `rastai-transport`, `rastai-diag` | mysql_async (`default-rustls-ring`, default features off), tokio |
| `rastai-server` | Daemon: Connect HTTP API, request gate and sessions, scheduling and chain driver, plugin host, import/export, ModelSpec analysis (live stats, memory, the one layer-placement planner), data-policy check, NodeHubService, MCP endpoint, static web app | daemon | every crate above except `rastai-plugin` and the two binding crates | axum, http-body, tokio, tonic, prost, serde_json, keyring |
| `rastai-cli` | The `rastai` binary: argument parsing (in-house), process modes, generated CLI verbs, offline `storage rebuild-index` | CLI, daemon, node | `rastai-server`, `rastai-node`, `rastai-mcp`, `rastai-store`, `rastai-core`, `rastai-transport`, `rastai-formats`, `rastai-proto`, `rastai-diag` | tokio, prost, serde_json |
| `rastai-codegen` (dev) | `tools/codegen/`: bins `rastai-formats-codegen`, `rastai-catalog-codegen` and `rastai-names-codegen` (12.6) | dev only | `rastai-formats`, `rastai-core`, `rastai-proto` (a command row's kind and stability are the generated enums, which `command_source.rs` writes as contract words), `rastai-diag` | serde_json |
| `rastai-crash-tests` (dev) | `tests/crash/`: the kill -9 matrix | dev only | `rastai-store`, `rastai-core`, `rastai-proto`, `rastai-diag`; `rastai-transport` (commands over daemon.sock). The rows run the debug `rastai` binary's `rastai serve --headless` as their daemon process, which `just test-crash` builds first | tokio, serde_json |
| `rastai-desktop` (`apps/desktop/src-tauri`) (M6) | Tauri shell: window, file associations, updater; starts or finds the daemon by running `rastai open --print-url` | desktop shell | none (spawns `rastai`, loads a URL; no HTTP) | tauri, tauri-build, Tauri updater plugin, serde, serde_json |

### 2.2 Python packages

| Package | Purpose | Process | Internal deps | External deps (§27) |
|---|---|---|---|---|
| `rastai_proto` | Generated protobuf and grpcio stubs | worker jobs | none | grpcio, protobuf runtime |
| `rastai_formats` | PyO3 wheel of `rastai-formats` + generated dataclasses for every document type; the safetensors header validator for Python | worker jobs, notebooks | none | none (native wheel) |
| `rastai_plugin` | Extension-point base classes, the in-process registry, the WorkerHost client, plugin test host | worker jobs, plugin modules | `rastai_proto`, `rastai_formats` | grpcio |
| `rastai_models` | ModelSpec compiler, blocks (attention variants, MoE, MLA, ALiBi, AttnRes), families, tensor I/O (header checks through `rastai_formats`), KV caches, static decode, LoRA, `apply_placement` (never plans) | worker jobs, notebooks | `rastai_formats`, `rastai_plugin` | torch; transformers only for the compat runtime (optional); onnx and onnxscript through `torch.onnx` (export jobs only) |
| `rastai_data` | Task detection, preview, converters (declarative + Python fallback), readers, MinHash, leakage, PII, loaders, image decoding | worker jobs | `rastai_formats`, `rastai_plugin` | tokenizers (HF, for token counts), pyarrow (Parquet), torchvision (`decode_image`), PyMySQL (the MySQL reader) |
| `rastai_lens` (M4) | Observation readouts, logit lens (fused), attention capture, entropy, SAE runtime, probes, steering/ablation hooks, live packets, summary layer, offline analysis math | worker jobs | `rastai_models`, `rastai_formats`, `rastai_plugin` | torch |
| `rastai_train` | Trainer loop, resume contract, checkpoints, anchors, all recipes | worker jobs | `rastai_models`, `rastai_data`, `rastai_lens`, `rastai_formats`, `rastai_plugin` | torch, torch.distributed; bitsandbytes (optional, QLoRA) |
| `rastai_rl` (M5) | Rollout manager, group advantages, GRPO/GSPO/PPO glue, Harbor task importer | worker jobs | `rastai_train`, `rastai_models`, `rastai_data`, `rastai_formats`, `rastai_plugin` | torch |
| `rastai_worker` | Job entry point (`python -m rastai_worker`), WorkerService server, event-log writer, hardware fingerprint, job-kind dispatch | worker jobs | everything above | grpcio; protobuf runtime (`event_payloads.py` only) |
| `rastai` (M4) | Public SDK: `load()`, `observe()`, `log()`, `connect()`, the wandb-compatible tracking surface, and the stable facades plugins use (`rastai.runtime`, `rastai.data`, `rastai.lens`, `rastai.train`) | notebooks, plugin modules | everything above except `rastai_worker` | torch |
| `rastai_psychology` (M4) | Psychology plugin module: command handlers, offline analysis jobs | plugin module, worker jobs | `rastai`, `rastai_plugin` only | torch |
| `rastai_eval` (M5) | Evaluation plugin module: suites, metrics, judges, Pass@k, Elo, perplexity, drift, benchmarks | plugin module, worker jobs | `rastai`, `rastai_plugin` only | torch |

### 2.3 Apps and JavaScript packages

All hand-written code here is plain JavaScript (`.js`, `.jsx`) with JSDoc types (12.4).

| Package | Purpose | Process | Internal deps | External deps (§27) |
|---|---|---|---|---|
| `@rastai/proto` | Generated protobuf-es messages and connect-es service stubs (`.js` + `.d.ts`) | browser | none | connect-es, protobuf-es runtime |
| `@rastai/formats` | Generated document types (JSDoc `@typedef` modules or `.d.ts`) + WASM validator | browser | none | none |
| `@rastai/catalog` | Generated error and term catalog | browser | none | none |
| `@rastai/ui` | Design system: theme tokens (5.6), locked security-UI tokens and components, components, Basic/Advanced primitives, diagnostics view | browser, iframes, viewer | `@rastai/catalog`; `@rastai/proto`, `@rastai/canvas`, `@rastai/viz` (JSDoc type imports only: `Diagnostic`, `CanvasColors`, `VizColors`) | react, react-dom |
| `@rastai/client` | Daemon client: Connect transport, credential (cookie or bearer), login, event subscription with resume, `CommandExecutor`, generated typed command wrappers | browser | `@rastai/proto`, `@rastai/formats` | connect-es, protobuf-es runtime |
| `@rastai/canvas` (M4) | WebGL2 graph renderer (nodes, edges, glyph atlas, hierarchy collapse); colors through `setColors` | browser, iframes, viewer | none | none |
| `@rastai/viz` (M4) | Charts, vector-space view, 3D data-flow view (WebGL2); colors through `setColors` | browser, iframes, viewer | `@rastai/canvas` (`gl` module only) | none |
| `@rastai/plugin` | JS plugin SDK: register sections/panels/commands, `PluginHost` (a `CommandExecutor`), event subscription, iframe bridge; generated declarations for authors | browser, iframes | `@rastai/client`, `@rastai/ui`, `@rastai/formats`, `@rastai/proto`, `@rastai/catalog` | react |
| `@rastai/psychology-ui` (M4) | Psychology section (in-process, first-party) | browser | `@rastai/plugin`, `@rastai/ui`, `@rastai/canvas`, `@rastai/viz` | react |
| `@rastai/eval-ui` (M5) | Evaluation section (in-process, first-party) | browser | `@rastai/plugin`, `@rastai/ui`, `@rastai/viz` | react |
| `@rastai/web` (`apps/web`) (M1) | The app: shell, plugin host (UI side), core sections. No domain logic (2.4 rule 9). | browser / Tauri webview | all packages above | react, react-dom |
| `@rastai/viewer` (`apps/viewer`) (M4) | Read-only viewer for replays and designs | browser (static) | `@rastai/formats`, `@rastai/ui`, `@rastai/canvas`, `@rastai/viz` | react |
| `@rastai/desktop` (`apps/desktop`) (M6) | Tauri front config; loads the URL `rastai open --print-url` prints | Tauri | none | Tauri 2, Tauri updater plugin |

### 2.4 Layering rules

1. A component imports only from its "Internal deps" column. Same-layer components never import each other. `@rastai/canvas` sits one layer below `@rastai/viz`, not beside it: viz imports canvas's `gl` module only (context, programs, buffers, frame loop, self-check), so the WebGL helpers exist once.
2. **Generated code is the bottom layer** (`rastai-proto`, `rastai_proto`, `@rastai/proto`, `@rastai/formats`, `@rastai/catalog`, `schemas/`, every `src/generated/` folder). It is never edited by hand and isn't part of review.
3. **Schema types are defined once** (§20): wire types in `proto/`, document and command-argument types in `rastai-formats`. Every other language gets generated types. No component re-declares them.
   - A document field that holds a wire type stores its protobuf JSON and never re-declares its fields (section 4, "Wire types inside documents").
   - **Allowed in-process twins of wire types**, and only these: `rastai-diag`'s `Diagnostic` and `Severity` (`rastai-diag` must not depend on `rastai-proto`, because it builds to WASM and sits under everything), and `rastai-core`'s static `CommandRow` and `EventTypeRow` (a `const` table can't hold `String`s; 7.3). A test in `rastai-core/tests/wire_round_trip.rs` checks that each twin's fields equal the proto message's fields. `CommandRow` may leave out only what registration fills in: `plugin_id`, `arguments_type`, `result_type`, `arguments_schema_json` and `result_schema_json`; `EventTypeRow` only `plugin_id`, empty for every core event type. Every other component uses the generated proto type.
   - **Settled in v1.1:** the registry stores the generated `CommandDescriptor` (`find_command`, `list_commands` return it; `descriptor_from_row` builds it from a `CommandRow`); there is no `RegisteredCommand`. There is no `JobRequest`: `submit_job(server: &Server, spec: JobSpec, node_id: &str) -> Result<String, Vec<Diagnostic>>` takes the generated `JobSpec`, fills `spec.job_id` and returns it. `CommandRow` uses the generated `CommandKind` and `Stability` enums.
4. **The UI talks to the daemon only through `@rastai/client`.** No JS package reads files or opens other sockets.
5. **Sections and plugins use only the public API:** in JS, `@rastai/plugin`, `@rastai/ui`, `@rastai/canvas` and `@rastai/viz`; in Python, `rastai` and `rastai_plugin`. This holds for first-party plugins too (§13).
6. **Engines never import plugins.** An engine that needs plugin behavior (a metric, a recipe, a reward) looks it up by name in the `rastai_plugin` registry. Registry names are namespaced by the contributing plugin: `rastai_rl` gets `eval.pass_at_k` from the registry, never by importing `rastai_eval`.
7. **The gateway never imports the store.** It logs through a `LogSink` (vault sink in the daemon, event-log sink in the node). **The store never imports the archive**; `rastai-archive` reads through `rastai-store`'s reader API and writes its cursors through the store's writer thread.
8. **External libraries are wrapped** in one module of the crate or package that owns them (2.5). `deny.toml` (`wrappers`) and `check-deps` enforce the owning crate; `check-imports` enforces the file for Python and JS.
9. **`apps/web` holds no domain logic.** Anything stateful or computed (a validation, a statistic, a plan, a filter that decides what a run is) is a command, so the CLI, MCP and scripts get it too. The UI renders, routes and keeps view state only: drafts, selection, open panels, layout, scroll. M1-49's three-surfaces test (`tests/e2e/three_surfaces/`) grows each milestone, and M10-E02 adds an API-only run of the core loop.
10. **One owner per algorithm.** When Rust and Python both need a result, one side computes it and the other calls it or reads its output:
    - **Safetensors header validation:** `rastai-formats` only. Python calls `rastai_formats.check_safetensors_header` and reads tensor bytes only after it accepts the header; both see the same `RRS-E60xx` code because there is one implementation.
    - **Layer placement across GPUs:** planned only by `plan_layer_placement` in `rastai-server/src/modelspec_analysis/layer_placement.rs`, which writes the ModelSpec `placement{}` field. `rastai_models/placement.py` has `apply_placement` only; the standalone SDK applies the field it finds (or one device when it is empty).
    - **Per-op shapes, parameter counts and FLOPs:** Rust live stats (`compute_design_stats`) and the Python compiler both match one golden file per op, `fixtures/ops/<op>.json`.
    - **GGUF byte encoding** is in `rastai-formats`; `rastai_models/io/gguf_writer.py` does the tensor side through the wheel. **BLAKE3** is in `rastai-formats` (`hashing.rs`; Python through the wheel).
11. **Plain JavaScript only** for hand-written frontend, plugin-UI and SDK code (ADR-0036). No TypeScript syntax anywhere outside generated folders.
12. **Psychology's interactive controls call core commands directly from the UI** (`chat.settings.set`, `chat.regenerate`, ...), never through the plugin's Python module. The module path is for validation and offline jobs. M4 has a latency budget test: p95 under 50 ms for the local UI → daemon → node → worker round trip of a slider change.

```mermaid
flowchart TD
  CLI["rastai-cli"] --> SRV["rastai-server"]
  CLI --> NODE["rastai-node"]
  SRV --> NODE
  SRV --> GW["rastai-gateway"]
  SRV --> MCP["rastai-mcp"]
  SRV --> ARCH["rastai-archive"]
  SRV --> STORE["rastai-store"]
  ARCH --> STORE
  ARCH --> TR["rastai-transport"]
  NODE --> GW
  NODE --> MCP
  NODE --> SBX["rastai-sandbox"]
  NODE --> TR
  NODE --> STORE
  GW --> TR
  MCP --> TR
  GW --> CORE["rastai-core"]
  MCP --> CORE
  STORE --> CORE
  SBX --> CORE
  TR --> CORE
  PLG["rastai-plugin"] --> FMT["rastai-formats"]
  PLG --> PROTO["rastai-proto (generated)"]
  CORE --> FMT
  CORE --> PROTO
  FMT --> DIAG["rastai-diag"]
  WASM["rastai-formats-wasm"] --> FMT
  PYB["rastai-formats-python"] --> FMT
```

Arrows mean "may depend on". `rastai-server` also reaches the lower crates directly (it is the composition root); the diagram leaves out those edges and the edges to `rastai-proto` and `rastai-diag` to stay readable. `rastai-plugin` sits beside `rastai-core`, not under it, because provider processes must not pull in the daemon. `rastai-archive` sits beside the gateway and MCP crates: only the daemon runs it, and nodes never hold archive credentials.

```mermaid
flowchart TD
  PSY["rastai_psychology (plugin)"] --> SDK["rastai (public SDK)"]
  EV["rastai_eval (plugin)"] --> SDK
  PSY --> PSDK["rastai_plugin"]
  EV --> PSDK
  WRK["rastai_worker"] --> RL["rastai_rl"]
  SDK --> RL
  RL --> TRN["rastai_train"]
  TRN --> LENS["rastai_lens"]
  TRN --> DATA["rastai_data"]
  LENS --> MOD["rastai_models"]
  MOD --> PSDK
  DATA --> PSDK
  PSDK --> PFMT["rastai_formats (PyO3)"]
  PSDK --> PPROTO["rastai_proto (generated)"]
  WEB["apps/web"] --> JSPLG["@rastai/plugin"]
  PUI["@rastai/psychology-ui and @rastai/eval-ui"] --> JSPLG
  PUI --> VIZ["@rastai/viz"]
  VIZ -->|"gl module only"| CANVAS["@rastai/canvas"]
  JSPLG --> CLIENT["@rastai/client"]
  JSPLG --> UI["@rastai/ui"]
  UI -->|"JSDoc type import only"| JSPROTO["@rastai/proto (generated)"]
  UI -->|"JSDoc type import only"| CANVAS
  UI -->|"JSDoc type import only"| VIZ
  CLIENT --> JSPROTO
  CLIENT --> JSFMT["@rastai/formats (generated)"]
```

The Python half reads bottom-up: `rastai_plugin` (base classes and registry) is low so engines can define their extension points on it. The public facade `rastai` is high so plugins get engine features without importing engines. In JS, plugin UIs and core sections reach the daemon only through `@rastai/plugin` → `@rastai/client`. The JS edges to note:
- `@rastai/viz` → `@rastai/canvas` is the only edge between the renderers. It reaches the `gl` module and nothing else in canvas.
- `@rastai/ui` names the `Diagnostic` type from `@rastai/proto` in a JSDoc `@typedef {import("@rastai/proto").Diagnostic} Diagnostic` line, so `DiagnosticView` doesn't re-declare it. In the same way `canvasColors` and `vizColors` return `CanvasColors` (owned by `@rastai/canvas`) and `VizColors` (owned by `@rastai/viz`) through `@typedef {import(...)}` lines. A JSDoc import is erased at build time, so it adds no runtime code to the static viewer or to iframes, and it creates no cycle: neither renderer imports `@rastai/ui` (they take colors through `setColors`). `check-imports` allows these three type-only edges and no others.

### 2.5 External libraries and their one wrapper file

Every §27 dependency (spec v5.4) and the one place that imports it. "Direct" means a foundation used throughout its owning component, as the spec allows.

| Library | §27 category | Owning component | Only imported in |
|---|---|---|---|
| serde, serde_json | Foundation | the crates in 2.1 | direct |
| tokio, axum | Foundation | the crates in 2.1 | direct (axum handlers only under `rastai-server/src/http/` and the gateway's endpoint files) |
| http-body | Foundation: HTTP (axum's body trait, which axum re-exports as `axum::body::HttpBody` without its frame type) | `rastai-server` | `http/connect.rs`: the frames of `EventService.Subscribe`'s streamed body |
| prost, tonic (with `tonic-prost`, tonic 0.14's prost codec, which the generated code calls) | Compatibility: protobuf | the crates in 2.1 (`tonic-prost`: `rastai-proto` only) | direct |
| hyper, hyper-util | Foundation: HTTP | `rastai-transport`, `rastai-sandbox` | `rastai-transport/src/http_client.rs`; `rastai-sandbox/src/engine_http.rs` |
| rustls, tokio-rustls, webpki-roots | Security: TLS | `rastai-transport` | `http_client.rs`. The crypto provider is `ring` (owner approval of 2026-10-14, spec v5.4.7; aws-lc-rs stays out). SHA-256 and HMAC for HF files, llama-server builds and (later) SigV4 come from the rustls crypto provider through this file; no new crate. |
| tower | Foundation: HTTP | `rastai-transport` | `grpc_channel.rs` (the connector tonic needs on Unix sockets) |
| rusqlite (bundled SQLite) | Foundation | `rastai-store` | `sqlite.rs` |
| libc | Foundation | `rastai-store` | `disk_space.rs`: one `statvfs` call, the only `unsafe` in the workspace (ADR-0033). `rastai_store::free_bytes` serves the store and the node. |
| blake3 | Security | `rastai-formats` | `hashing.rs` |
| miniz_oxide | Compatibility: zip | `rastai-formats` | `zip/inflate.rs` (DEFLATE instead of an in-house decoder, ADR-0037) |
| ed25519-dalek | Security | `rastai-node` | `identity.rs` (daemon and node keys, release and update signatures) |
| tokenizers (HF) | Compatibility | `rastai-gateway` | `tokenizer.rs` |
| minijinja | Compatibility | `rastai-gateway` | the chat-template module: `chat_template.rs` and `template_methods.rs` |
| keyring | Security: OS keychain (wired in by #322) | `rastai-server` | `keychain.rs` |
| ring (its `aead` module) | Security: ChaCha20-Poly1305 for `secrets.enc` (8.5; owner approval of 2026-10-15 on issue #74). Also rustls's crypto provider, under `http_client.rs` (row above) | `rastai-server` | `secrets_file.rs` |
| mysql_async (`default-rustls-ring`) | Compatibility: MySQL client (MIT OR Apache-2.0) | `rastai-archive` | `mysql.rs` |
| wasm-bindgen | Foundation: bindings | `rastai-formats-wasm` | `bindings/wasm/src/lib.rs` |
| pyo3 | Foundation: bindings | `rastai-formats-python` | `bindings/python/src/lib.rs` |
| tauri, Tauri updater plugin (`tauri-plugin-updater`) | Foundation, deferred with the desktop shell to M6 (ADR-0040) | `rastai-desktop` (`apps/desktop/src-tauri`) | direct |
| PyTorch (`torch`) | Foundation | Python engines | direct (its compound license includes `Apache-2.0 WITH LLVM-exception`, from vendored LLVM code, which has a named license entry in `deps/allowlist-python.json`) |
| `torch.onnx` with `onnx`, `onnxscript` | Foundation | `rastai_models` | `onnx_export.py` (export jobs only) |
| `torch.distributed` | Foundation | `rastai_train`, `rastai_worker` | `rastai_train/distributed.py`, `rastai_worker/distributed.py` |
| torchvision (`torchvision.io.decode_image`) | Foundation: PyTorch row | `rastai_data` | `image_decode.py` (PNG and JPEG instead of in-house decoders, ADR-0037; brings pillow and numpy into each lock as transitive packages; pillow (MIT-CMU/HPND) and numpy (0BSD) have named license entries in `deps/allowlist-python.json`) |
| HF `transformers` (optional) | Engine (optional) | `rastai_models`, tests | `compat/transformers_runtime.py`; `tests/parity/hf_reference.py` (its transitive packages `safetensors`, `huggingface_hub` and `regex` are imported by no file in `tests/`, `tools/` or `crates/*/tests/support/`: `check-imports`, M2-08) |
| HF `tokenizers` (Python) | Compatibility | `rastai_data`, tools | `tokenization.py`; `tools/fixtures/make_parity_tokenizer.py` (writes the parity tokenizer fixture, M2-08) |
| bitsandbytes (optional) | Kernel | `rastai_train` | `kernels/four_bit_linear.py` |
| grpcio | Compatibility: protobuf | `rastai_worker`, `rastai_plugin` | `rastai_worker/worker_server.py` and its test (`tests/test_worker_server.py`, which calls `WorkerService` as the node does and serves a fake `WorkerHostService`); `rastai_plugin`'s host client (`host.py`) and its test (`tests/test_host.py`, which serves a fake `WorkerHostService`); the generated `rastai_proto` code and its own tests (`check-imports` lets a package's tests use a library the package may use throughout) |
| Python `protobuf` | Compatibility: protobuf | generated code | generated code, `rastai_worker/event_payloads.py`, the ONNX importer's generated module |
| pyarrow | Compatibility: Parquet | `rastai_data` | `readers/parquet.py` |
| PyMySQL | Compatibility: MySQL client (MIT) | `rastai_data` | `readers/mysql_reader.py` |
| react, react-dom | Foundation | JS packages | direct |
| connect-es, protobuf-es | Compatibility: protobuf | `@rastai/proto`, `@rastai/client` | generated code; `packages/client/src/connection.js`. The client's tests, and `@rastai/plugin`'s host tests through the subpath `@rastai/client/testing/fake-daemon`, reach them through `packages/client/src/testing/fake-daemon.js` (connect-es's in-memory router, frontend layout 3.5); only `packages/client/src/proto-golden.test.js` imports protobuf-es itself, to re-encode what the client decoded |
| OS tools `setsid`, `kill`, `unshare` | Foundation: the OS | `rastai-node` | `spawn.rs`, `signals.rs`, `plugin_modules.rs` |
| OS tools `nvidia-smi`, `rocm-smi` | Foundation: GPU drivers | `rastai-node` | `hardware.rs`, `telemetry.rs` (read-only) |
| OS tool `df` | Foundation: the OS | `rastai-store` | approved; used only if ADR-0033 is ever withdrawn (`free_bytes` fallback) |
| uv, llama-server, OpenSSH, Docker/Podman | Foundation, Engine | `rastai-node`, `rastai-transport`, `rastai-sandbox` | `environments.rs`; `fast_runtime.rs`; `ssh.rs`; `engine_http.rs` (external binaries, never linked) |
| typescript (the package) | Dev tooling: checker only | `just check-js` | runs `tsc --noEmit -p jsconfig.json` in checkJs mode; never ships, nobody writes TS syntax |
| `@types/react`, `@types/react-dom` | Dev tooling: checker only | `just check-js` | React's type declarations, which only the checker reads (no code imports them); they let `tsc` check JSX (M1-51, owner approval of 2026-10-13) |
| vite, vitest, `@vitest/browser` (with its Playwright provider `@vitest/browser-playwright`), pnpm, prettier, Playwright, axe-core, Tauri CLI (deferred with the desktop shell, ADR-0040) | Dev tooling | JS workspace | build, tests, formatting, packaging; `vitest.config.js` runs `*.browser.test.jsx` in Chromium and WebKit through Playwright |
| pytest, ruff | Dev tooling | Python workspace | tests, lint and format |
| buf, cargo-deny, cargo-fuzz, maturin, wasm-bindgen-cli, dist, release-please, just | Dev tooling | repo | build, codegen, release. buf's plugins (node layout 3.4): `protoc-gen-prost` and `protoc-gen-tonic` (cargo install), `protoc-gen-es` (`package.json`), grpcio-tools (the cpu environment's dev group) |

**Never bundled:** MySQL server and MariaDB are GPL-2.0. Rastai never bundles or distributes them; the user runs their own. The clients are `mysql_async` and PyMySQL only: not sqlx (RUSTSEC-2023-0071 through `rsa`), not Oracle's connectors, not mysqlclient. MinIO is a test-only CI service (the `mysql-archive` job's S3 target), never shipped.

**Enforced owners:** `deny.toml` `wrappers` pins each single-owner crate to its owner (`tokenizers` and `minijinja` to `rastai-gateway`; `rusqlite` and `libc` to `rastai-store`, with libc's allowed third-party parents listed beside it: `cpufeatures` (under `blake3`), `tokio`, `mio`, `socket2`, `tokio-util` and `hyper-util` (tokio's sockets and tonic, M1-41), and `signal-hook-registry` and `errno` (tokio's `signal` feature, M1-26, and its `process` feature, M1-42); `pyo3` and `wasm-bindgen` to the binding crates; `keyring` to `rastai-server`; `ring` to `rastai-server`, with `rustls` and `rustls-webpki` as its allowed third-party parents; `blake3` and `miniz_oxide` to `rastai-formats`; `ed25519-dalek` to `rastai-node`; `mysql_async` to `rastai-archive`), and `check-imports` checks the file inside the owner.

**Never carried over from the spike:** `reqwest`, `futures-util`, `memmap2`. `deny.toml` bans `anyhow`, `thiserror`, `reqwest`, `memmap2`, `openssl`, `openssl-sys`, `async-trait`, `schemars` and `sqlx`. `schemars` comes back only by the rule in 5.4. Two banned crates have one allowed third-party parent each, at build time: `anyhow` under `prost-derive` and `async-trait` under `tonic`, whose generated service traits are `#[async_trait]` traits (12.2).

---

## 3. Processes and Boundaries

### 3.1 Processes

| Process | Started by | Binary / entry | Lifetime | Notes |
|---|---|---|---|---|
| **Daemon** | `rastai` or `rastai open` (the Tauri shell runs `rastai open --print-url`), `rastai serve`, systemd user unit | `rastai serve [--headless]` | until stopped | Control plane. Holds `rastai.db`, `vault.db`, the gateway, plugin host, scheduler and, when configured, the archiver. Single instance per user (flock on `daemon.lock`). |
| **Embedded node** | daemon | same process, own tokio runtime | with the daemon | Serves NodeService on `node.sock` and the daemon reaches it over that socket, like a remote node. In-process only means same OS process. |
| **Standalone node** | `rastai node pair --ssh` installs it; a systemd user unit (`rastai-node.service`) runs it | `rastai node serve` | until stopped | Same code as the embedded node. `rastai node init --daemon-key <key>` creates its identity on a box. |
| **Python worker job** | node | `<env>/bin/python -m rastai_worker run --job-file runs/<run_id>/job.json` | one job | Own process group (`setsid`). Survives daemon and node restarts; the node reattaches. Extra ranks: `python -m rastai_worker rank --job-file <path> --rank <n>`. |
| **Plugin Python module** | node, when a plugin with a `python` entry is enabled | `python -m rastai_worker plugin --plugin <plugin_id> --job-file <path>` | while the plugin is enabled | A worker job of kind `plugin_module`. Network off by default, enforced by a network namespace (8.8). |
| **llama-server** | node | pinned build from `deps/engines/llama-server.json` | while a Fast-runtime model is loaded | Loopback only, random port, random `--api-key` per launch, saved (mode 0600) in the `serve_fast` job's `job.json` so a restarted node re-adopts a live server (plan §10 row 26). |
| **Sandbox container** | node via the Docker/Podman engine | OCI image from the harness | one rollout or one Pass@k sample | Labeled `rastai.node_id`, `rastai.run_id`, `rastai.job_id`, `rastai.sandbox_id`; network off, or only the harness's hosts through the egress proxy on network `rastai-egress-<run_id>`. |
| **UI** | Tauri or the user's browser | `apps/web` served by the daemon at `/` | per window | HTTP only. |
| **Plugin UI iframe** | UI | `/plugins/<plugin_id>/<version>/ui/<entry>` (`/plugins/<plugin_id>/dev/ui/*` under `plugin.dev`) | per panel | `sandbox="allow-scripts"`; no same-origin, no cookie. Third-party plugins only. |
| **Provider process** (Phase 3) | daemon | binary from the plugin's `provider` entry | while the plugin is enabled | gRPC compute-target provider. |
| **MCP stdio bridge** | an MCP client (Claude Desktop, etc.) | `rastai mcp` | per client session | Forwards MCP JSON-RPC to the daemon's `/mcp` with the scoped token in `RASTAI_TOKEN`. |
| **Viewer** | user | static `apps/viewer` | per tab | Reads files locally with WASM; no daemon. |

There is **no managed vLLM process** in the prototype (owner decision 8). An external vLLM server is reached through `OpenAiAdapter` as an OpenAI-compatible endpoint, and its chats replay at `proxy` fidelity. A managed vLLM engine is planned after the prototype.

CLI process modes (`rastai-cli` `modes.rs`): `rastai open [--print-url] [--replace-older-daemon]`, `rastai serve [--headless]`, `rastai node serve`, `rastai node init --daemon-key <key>`, `rastai node check-update` (L2), `rastai mcp`, `rastai tunnel <user@host>`, `rastai storage rebuild-index` (offline, daemon stopped, outside the command registry), `rastai validate <file>` (local, daemon-free). Every other verb is generated from the command registry (6.1).

```mermaid
flowchart LR
  UI["UI: browser or Tauri webview"]
  IFR["Plugin UI iframe"]
  EXT["CLI, Navi, MCP clients"]
  D["Daemon: rastai serve"]
  EN["Embedded node"]
  RN["Remote node: rastai node serve"]
  W["Python worker jobs"]
  PM["Plugin Python modules"]
  LS["llama-server"]
  DE["Docker or Podman engine"]
  SB["Sandbox containers"]
  PR["Provider processes, Phase 3"]
  API["Third-party model APIs"]
  HF["Hugging Face Hub"]
  ARC[("Owner's MySQL or MariaDB archive, optional")]
  OBJ[("Archive blob target: folder, later S3")]
  IFR -->|"JSON-RPC over postMessage"| UI
  UI -->|"Connect over HTTP, loopback"| D
  EXT -->|"HTTP, MCP, Unix socket"| D
  D -->|"gRPC over node.sock"| EN
  D -->|"gRPC over SSH-forwarded socket"| RN
  EN -->|"gRPC over per-job socket"| W
  EN -->|"gRPC over per-job socket"| PM
  EN -->|"HTTP loopback plus API key"| LS
  EN -->|"Docker HTTP API"| DE
  DE --> SB
  D -->|"gRPC over Unix socket"| PR
  D -->|"HTTPS"| API
  EN -->|"HTTPS"| HF
  D -->|"MySQL protocol over TLS, one way"| ARC
  D -->|"files or HTTPS"| OBJ
```

Not obvious from the picture:
- A remote node has the same arrows to its own workers, llama-server, engine and HF as the embedded node.
- Node-originated calls (heartbeats, plugin modules running commands, judges using an API model) go node → daemon on `NodeHubService`, through a reverse-forwarded socket on SSH.
- Nothing listens on a non-loopback interface by default. The remote UI uses an SSH tunnel to the headless daemon (`rastai tunnel`).
- Only the daemon talks to the archive. Nodes never get archive credentials. A MySQL **dataset** reader (`rastai_data/readers/mysql_reader.py`) is a different path: it runs inside a `data_import` job with a short-lived credential (3.2).

### 3.2 Who talks to whom

| From → To | Transport | Protocol | Auth |
|---|---|---|---|
| UI → daemon | HTTP/1.1 on `127.0.0.1:47820` | Connect (protobuf binary by default, JSON accepted) for `CommandService`; `EventService` binary only in the prototype; plain GETs for blobs and static files | Session cookie (HttpOnly, SameSite=Strict) from a one-time login code, **bound to the origin that redeemed it**; Host and Origin checked on every request (rules below) |
| Tauri shell → daemon | none directly | the shell runs `rastai open --print-url` | The CLI starts the daemon if needed, mints a one-time code with `token.login_code.create` over `daemon.sock` (peer credentials), and prints one `DesktopLaunchInfo` JSON line. The shell opens that URL, which carries `#login=<code>` in the fragment, and passes file paths to the web app as a `#/open?path=` fragment (the web app runs `file.open`). The shell never reads `owner.token`, computes a code or makes an HTTP request. |
| CLI → daemon | Unix socket `daemon.sock` | Connect (JSON, plus binary for `Subscribe`), plain HTTP over the local socket | Peer credentials (`SO_PEERCRED`, same uid); the socket directory is 0700 |
| Navi, scripts → gateway | HTTP on loopback, `/v1/*` | OpenAI and Anthropic HTTP APIs | Bearer scoped token (`chat` scope, optionally `gateway.spend`) |
| MCP client → daemon | `rastai mcp` stdio bridge, or HTTP `/mcp` | MCP JSON-RPC (Streamable HTTP on `/mcp`) | Bearer scoped token |
| Daemon → embedded node | Unix socket `node.sock` | gRPC (tonic), `NodeService` + `SandboxService` | Peer credentials + handshake token (the session token in the gRPC metadata key `rastai-session-token` on every call after `Handshake`, 4.4) |
| Daemon → remote node | OpenSSH child process forwarding `<runtime>/remote/<node_id>/node.sock` to the remote `node.sock` (`ssh -N -L`) | gRPC, same services | SSH with the host key pinned in `<data>/node/ssh_known_hosts`; the handshake proves the node's Ed25519 identity (signed challenge) and the daemon's |
| Node → daemon | the embedded node calls `node-hub.sock` directly; a remote node calls a fresh `<runtime>/node-hub-<session_id>.sock` on its side, reverse-forwarded (`-R`) in the same SSH session | gRPC, `NodeHubService` | Socket peer + node session token from the handshake, in the gRPC metadata key `rastai-session-token` (4.4) |
| Node → worker job | per-job Unix socket `jobs/<job_id>.sock` | gRPC, `WorkerService` (worker serves, grpcio) | `RASTAI_JOB_TOKEN` (32 random bytes, as 64 lowercase hex characters) in the gRPC metadata key `rastai-job-token` (4.5); socket dir 0700; only BLAKE3(token) is on disk (`job.json` `job_token_hash`) |
| Worker job → node | per-node Unix socket `worker-host.sock` | gRPC, `WorkerHostService` (node serves) | the same job token in the same metadata key; the node maps token → job → permissions |
| Worker job → event log | file `runs/<run_id>/events.log` | append-only frames (section 7) | file ownership (one writer) |
| Node → llama-server | HTTP on `127.0.0.1:<random>` | llama-server `/completion`, `/health`, `/tokenize` (checks only) | `--api-key`, random per launch |
| Node → container engine | `/run/user/<uid>/podman/podman.sock` or `/var/run/docker.sock` | Docker Engine HTTP API | socket permissions |
| Rollout worker → sandbox | through the node (`WorkerHostService.ExecInSandbox`, `ListTools`, `CallTool`) | Docker exec streams, proxied; MCP through the node's `rastai-mcp` client | containers never see a Rastai socket |
| UI → plugin iframe | `window.postMessage` | JSON-RPC 2.0, MCP Apps compatible (4.8) | host checks `event.source`; calls limited by the plugin's `commands:[scopes]` permission |
| Daemon → plugin Python module | via node → `WorkerService.HandleCommand` | gRPC | job token; the plugin principal is attached to every follow-up call |
| Daemon → provider process | Unix socket path given in `RASTAI_PROVIDER_SOCKET` | gRPC, `ProviderService` | socket dir 0700 + token in metadata; credentials fetched from the keychain per call |
| Gateway → third-party APIs | HTTPS (rustls) | OpenAI / Anthropic / OpenAI-compatible HTTP (an external vLLM included) | API keys from the OS keychain, read per request |
| Node → Hugging Face Hub | HTTPS (rustls) | HF Hub HTTP API (in-house client) | HF token as a short-lived value from `NodeHubService.GetSecret` (`hf_download`, `hf_upload`) |
| Daemon → archive database (M11) | TCP with TLS (required), or a loopback / Unix-socket connection without TLS | MySQL protocol (`mysql_async`), one way, idempotent upserts | the daemon's own revocable MySQL user; password in the keychain account `archive.mysql`; `archive.purge` takes separate admin credentials per call |
| Daemon → archive blob target (M11) | a mounted folder (NAS, USB, NFS, SMB); later S3-compatible HTTPS through `rastai-transport` | file writes (`.incoming/` then rename); later S3 with in-house SigV4 signing | folder permissions; keychain account `archive.objects` for S3 |
| Data-import job → MySQL server (dataset source) | TCP with TLS (same policy as the archive) | MySQL protocol (PyMySQL, server-side cursor) | the node calls `NodeHubService.GetSecret` (purpose `mysql:<connection_name>`) just before it spawns the `data_import` worker and passes the value in `RASTAI_SOURCE_SECRET`, an environment variable of that one process; never in `job.json`, logs or events; `rastai_worker` reads it once at start and removes it from `os.environ`. `JobSpec.network_hosts` holds the one MySQL host; the daemon releases the credential only for that host and the reader connects only there. Ordinary worker jobs have no packet filter, so this is a permission, not a network sandbox (node layout §7.9). |

**Sign-in and the request gate (ADR-0034, accepted; it supersedes in part ADR-0007 decisions 3 and 4, ADR-0006 decision 4 and ADR-0001 decision 5):**
- **Host.** Any loopback host name (`127.0.0.1`, `localhost`, `::1`) on any port; anything else is `RRS-C1003` (DNS rebinding). An SSH tunnel often forwards a different local port, so the port isn't checked.
- **Origin.** When present, Origin must equal `http://` plus Host, else `RRS-C1004`. Origin `null` (a sandboxed iframe) is refused.
- **Sessions are bound to the origin that redeemed the login code.** `POST /api/login` records that origin with the session. Browsers don't isolate cookies by port, so a page served from another loopback port receives the same cookie; its requests carry its own Origin and are refused with `RRS-C1004`.
- **A cookie request with no Origin** is accepted only for `GET` and `HEAD` with `Sec-Fetch-Site` equal to `same-origin` or `none` (blob downloads, images, the app's own static files). Any other cookie request without Origin is `RRS-C1004`.
- **Cookie requests other than `GET`/`HEAD` also carry `Rastai-Session-Key`** (ADR-0034 decision 10), the per-session key `POST /api/login` returns. The web app holds it in memory only (never a cookie, `localStorage` or `sessionStorage`). A missing or wrong key is `RRS-C1002`. This closes the replay gap that Origin and Fetch Metadata leave: they are enforced only by browsers, so a non-browser process on another loopback port that receives the cookie could forge both. A page reload loses the key and signs in again with a new login code. Bearer requests don't use the key.
- **Bearer requests** may omit Origin (curl, Navi, scripts). If they send one, the Origin rule applies.
- **Cross-origin browser clients are refused in v1.** The two future routes, both Phase 2: daemon-hosted alternative UIs on the daemon's own origin, and an origin allowlist with pairing (CORS only on demand).
- **`owner.token`** with any mode other than 0600 (readable or writable by group or others, such as 0644 or 0620): the daemon refuses to start with `RRS-C1008` and the fix `chmod 600 <path>`; it never rotates or rewrites the file.
- **Reattach order:** on restart the node waits for the worker's `WorkerHostService.Register`, checks BLAKE3(token) against `job.json` `job_token_hash` (with pid, `boot_id` and `process_start_ticks`), and only then calls `Hello`.
- **Plugin UIs** get no principal of their own: the UI bridge sends the call with the owner's cookie and sets `ExecuteRequest.acting_plugin_id`, which only narrows the principal to the plugin's grant (plan §10 row 3; no header). Only the owner may send it; any other caller is refused with `RRS-C1005` (4.2).

### 3.3 Daemon HTTP surface

One axum server serves both `127.0.0.1:47820` (falling back to the next free port in 47820–47829, written to `<runtime>/daemon.port`) and `daemon.sock`.

| Path | Purpose |
|---|---|
| `POST /rastai.commands.v1.CommandService/Execute`, `/ListCommands` | Connect unary |
| `POST /rastai.events.v1.EventService/Subscribe` | Connect server-streaming (binary only in the prototype) |
| `POST /rastai.events.v1.EventService/ListEventTypes` | Connect unary: the event-type registry with stability (4.3) |
| `POST /api/login` | exchange a one-time login code for the session cookie `rastai_session_<daemon id prefix>`, bound to the request's Origin, and the session key that later non-GET requests send as `Rastai-Session-Key`. The request body is `{"code": "<64 lowercase hex>"}`, the login code: 32 random bytes encoded as hex, the form `token.login_code.create` returns. The response body is `{"session_key": "<64 lowercase hex>"}`: 32 random bytes encoded as hex, and that hex text is the key. The daemon keeps only the BLAKE3 hash of the hex text (`hash_bytes`), and the gate hashes the header's text the same way, without decoding it. The web app reads the code from the `#login=<code>` URL fragment, which browsers never send to servers or put in a Referer header. Codes are single use and expire after 60 s. |
| `GET /api/health` | `{"status", "version", "apis", "plugin_api", "node_protocol"}`; no auth |
| `GET /api/blobs/<hash>` | blob download with HTTP Range |
| `PUT /api/blobs` | upload (drag-drop files, up to `MAX_BROWSER_UPLOAD_BYTES`, 256 MiB); returns `BlobRef` |
| `/v1/chat/completions`, `/v1/completions`, `/v1/models` | OpenAI-compatible gateway; model-name suffixes `:inspectable`, `:fast`; header `X-Rastai-Incognito: 1` |
| `/v1/messages` | Anthropic-compatible gateway |
| `/mcp` | MCP Streamable HTTP |
| `/plugins/<plugin_id>/<version>/ui/*`, `/plugins/<plugin_id>/dev/ui/*` | plugin UI assets (static) |
| `/` | the web app (embedded in the binary) |

Clients identify themselves with the header `Rastai-Client: <name>/<version>`. The web app's URL fragment grammar is `#[/<section_id>/<segments>][?<query>]`, with the reserved keys `login` and `path` (`#/open?path=<file>` from the desktop shell).

---

## 4. Wire Contracts

All wire types live in `proto/rastai/<package>/v1/*.proto`, one file per service or message group (file names in the node layout §3.1). Rules:
- Times are `int64 <name>_unix_ms`. Sizes are `uint64 <name>_bytes`. No `google.protobuf.Timestamp`.
- Ids are `string` in the formats from section 8.6. Hashes are `string` `blake3:<64 hex>`.
- Document and command-argument payloads cross the wire as `string <name>_json`, validated by `rastai-formats` at both ends. That keeps one owner per schema (§20).
- **Wire types inside documents** (the reverse case). A document field that holds a wire type stores the protobuf JSON mapping of the generated message. Proto field names stay `snake_case`; 64-bit integers are strings and enums are names, as the mapping says. `rastai-formats` describes the field as `FieldKind::Proto("rastai.common.v1.HardwareFingerprint")` and never re-declares its fields. The fields under this rule are `HardwareFingerprint` (run record, replay), `JobSpec` (run record) and `SamplingSettings` (conversation messages).
  - Layer 2 checks only that the value is a JSON object, because `rastai-formats` must not depend on `rastai-proto` (it builds to WASM). The component that reads the field decodes it into the generated message, which checks it: `fromJson` from `@rastai/proto` in JS, `json_format.ParseDict` into the `rastai_proto` message in Python, and `rastai-core/src/proto_json.rs` into the `rastai-proto` struct in Rust. A decode failure is an `RRS-E1xxx` structure diagnostic at the field's path.
  - Generated document types give the field as a plain JSON object, with a doc comment that names the message. That way `@rastai/formats` and `rastai_formats` don't depend on the proto packages.
  - `proto_json.rs` is hand-written, one encode and one decode function per message under this rule (nested messages included): `job_spec_to_json`, `job_spec_from_json`, and the same pair for `HardwareFingerprint` and `SamplingSettings`. prost has no proto3 JSON mapping and §27 lists no crate for one. This is the same approach as the daemon's Connect JSON codec (`rastai-server/src/http/connect_json.rs`, six messages). Both are checked against protobuf-es goldens in `fixtures/proto-golden/`.
- Every failure carries a `rastai.common.v1.Diagnostic` with a catalog code. gRPC status is `OK` whenever the call itself ran; transport-level failures use gRPC status codes.
- Field numbers are never reused; `buf breaking` runs in CI; golden messages live in `fixtures/proto-golden/`.
- **What `buf breaking` can't see:** `arguments_json`, `result_json` and every other `_json` payload are strings to protobuf, and it doesn't know an event type's name, class or stability. `tools/checks/check-schema-diff` covers that gap from M1 (12.6): it diffs the generated `schemas/commands/` and `schemas/events/` against the base branch, fails a breaking change to a `stable` or `deprecated` command or event type, and requires a change to this file for any change at all. Every command and event type stays `preview` until the stable commands API 1.0 subset (Phase 2), so in the prototype the check mostly enforces the contracts update.
- **JSON for `EventService`** is not in the prototype. If a client that can't use protobuf needs the stream, a generated proto-JSON codec is added (M9 if needed, else Phase 2).

### 4.1 `rastai.common.v1`

Files `diagnostic.proto`, `blob.proto`, `hardware.proto`, `resources.proto` and `states.proto` (node layout 3.1). Enum values carry their enum's name as a prefix and start at `<ENUM>_UNSPECIFIED = 0` (buf's STANDARD lint): `SEVERITY_ERROR`, `JOB_STATE_QUEUED`, `LEASE_CLASS_PINNED`. Golden messages: `fixtures/proto-golden/common/`.

| Message / enum | One line |
|---|---|
| `Diagnostic` | `code`, `severity` (`Severity`: ERROR/WARNING/INFO), `message`, `path`, `fix_text`, `fix_command_id`, `fix_arguments_json`. `path` grammar: `[<file>[:<line>:<column>]][#<json pointer>]` |
| `BlobRef` | `hash`, `size_bytes`, `media_type` |
| `HardwareProfile` | `cpu_model`, `cpu_count`, `ram_total_bytes`, `disk_free_bytes`, `repeated GpuInfo gpus`, `driver_version`, `backend` (the environment the node picked: `cuda13`, `cuda126`, `rocm` or `cpu`), `int64 self_test_unix_ms` (when the last self-test finished; 0 before any self-test and after a fingerprint change makes it stale) and `repeated SelfTestVerdict self_tests` (ascending by `gpu_index`: one per GPU a self-test reached, and one per detected GPU the environment pick can't use; a GPU with none is untested; empty on a machine without GPUs) and `repeated Diagnostic notes` = 10 (M2-21: what detection and the environment pick noted, in the order found: `RRS-H0001` when the pick is `cpu`, `RRS-H0002` for a detection tool that failed or timed out, `RRS-H4001`, `RRS-H4003` and `RRS-H4004` from the pick (`EnvironmentChoice.notes`, flows/platform.md 1.2), and `RRS-H4002` when the node's own environment sets `HSA_OVERRIDE_GFX_VERSION`, which it removes from every job it spawns; empty when there is nothing to say. Detection makes them at every node start; the copy `hardware_profile.json` holds is never read back, since the node keeps only the self-test fields from that file, 4.4). The self-test fields come from `hardware_profile.json` and the `doctor_selftest` job (4.4) |
| `SelfTestVerdict` | `gpu_index`, `usable` (true when the GPU passed every check the self-test ran, warnings included), `Diagnostic diagnostic` (the error or warning that decided the verdict, RRS-H1001 to RRS-H1004, or the pick's RRS-H4004 for a GPU the node's environment can't use, 4.4 and 10.3; unset when the GPU passed cleanly). Also the payload of `hardware.gpu_self_tested` (7.3) |
| `GpuInfo` | `index`, `name`, `architecture` (e.g. `sm_120`, `gfx1100`), `vram_bytes`, `vendor`, `driver_version` |
| `HardwareFingerprint` | `environment_hash`, `repeated GpuInfo gpus`, `driver_version`, `backend_version`, `torch_version`, `dtype`, `quantization`, `attention_kernel`, `uint64 seed`, `deterministic`. Where each field comes from: the paragraph below the table |
| `ResourceRequest` | `gpu_indices`, `vram_bytes`, `vram_bytes_per_gpu[]` (per-GPU sizes for a placed model, parallel to `gpu_indices`), `lease_class`, `cpu_count`, `ram_bytes`, `sandbox_count`, `optional bool may_reclaim_evictable` (unset reads as `true`; auto-run evals and analysis jobs set `false`) |
| `NodeTelemetry` | `sampled_unix_ms`, `repeated GpuTelemetry gpus`, `ram_used_bytes`, `ram_total_bytes`, `disk_free_bytes` |
| `GpuTelemetry` | `gpu_index`, `utilization_percent` (`uint32`), `vram_used_bytes`, `vram_total_bytes`, `temperature_celsius` and `power_watts` (`float`), `repeated ProcessVram processes` |
| `ProcessVram` | `pid`, `vram_bytes` |
| `JobState`, `RunState`, `ModelState`, `LeaseState`, `NodeState`, `SandboxState`, `PluginState`, `EvalRunState` | enums mirroring section 9 |
| `EventClass` | `DURABLE`, `EPHEMERAL` |
| `Stability` | `PREVIEW`, `STABLE`, `DEPRECATED`. Every command and event type is `PREVIEW` until Phase 2 (owner decision N3). `check-schema-diff` reads it from the generated schemas (12.6). |
| `RuntimeKind` | `INSPECTABLE`, `FAST`, `COMPAT`, `API` |
| `LeaseClass` | `EVICTABLE`, `PINNED` |

**Where `HardwareFingerprint` comes from (M2-20).** The worker fills it in `hardware_fingerprint.py` (Python layout), from its own process and its `job.json`; it runs no detection tool (no `nvidia-smi`, `rocm-smi` or `system_profiler`). The sources are the same on Linux, macOS and Windows, because every one is either torch or `job.json`:

| Field | Source | When the source has nothing | On a CPU-only machine |
|---|---|---|---|
| `environment_hash` | `job.json` `environment_lock_hash` (8.4) | empty (a named environment folder of an advanced user has no lock) | CPU-sourced: `blake3:<64 hex>` of the `cpu` environment's lock; empty only for a named folder such as `.dev/envs/cpu` |
| `gpus` | one `GpuInfo` per GPU the job sees, in visible order: `index` = the physical index at that position of the job's sorted `gpu_indices`; `name` = `torch.cuda.get_device_properties(i).name`; `architecture` = `sm_<major><minor>` from the properties on CUDA, `gcnArchName` up to its first `:` on ROCm; `vram_bytes` = `total_memory`; `vendor` = `nvidia` when `torch.version.cuda` is set, `amd` when `torch.version.hip` is set; `driver_version` = the job's `hardware_profile.driver_version` | an empty list: a CPU job, a CPU build of torch, macOS | no source: empty list |
| `driver_version` | `job.json` `hardware_profile.driver_version` (the node's detection, 4.4) | empty (no GPU detected) | no source: empty |
| `backend_version` | `torch.version.cuda`, else `torch.version.hip` | empty (a CPU build) | no source: empty |
| `torch_version` | `torch.__version__` | never empty: the worker can't run without torch | CPU-sourced: non-empty (`2.14.1+cpu`) |
| `dtype` | the job's compute dtype as a torch dtype name without the `torch.` prefix (`float32`, `bfloat16`) | never empty: every job that writes a fingerprint has one | CPU-sourced: non-empty |
| `quantization` | the job's weight quantization | empty when the weights aren't quantized | CPU-sourced: the job's value; empty for the self-test, which quantizes nothing |
| `attention_kernel` | the kernel the job resolved (`eager` and the others of ADR-0027) | never empty: `eager` when nothing faster is used | CPU-sourced: non-empty (`eager`) |
| `seed` | the job's seed | 0 when the job uses none | CPU-sourced: the job's seed (20 for the self-test) |
| `deterministic` | `torch.are_deterministic_algorithms_enabled()` | false | CPU-sourced: true for the self-test |

"Filled on CPU" (plan M2-20 test) is read as "every field holds what its source gives" (14 row 32, the owner's to overrule): a field with no source on a CPU-only machine (`gpus`, `driver_version`, `backend_version`) keeps the proto's "empty means none", because a sentinel word would be a second spelling of it. The test is exact: `hardware_fingerprint` on a CPU worker, with a `job.json` that has an `environment_lock_hash`, a quantization and a seed, must give each field its value in the last column, and each CPU-sourced field (`environment_hash`, `torch_version`, `dtype`, `quantization`, `attention_kernel`, `seed`, `deterministic`) must be non-empty, non-zero or true. A field is never left unset because its source was not read. In M2 only the `doctor_selftest` job writes a fingerprint (`hardware.self_test_started`, 7.3); `run.json`'s `hardware_fingerprint` for other runs is filled by the task that first records it (14, row 31).

### 4.2 `rastai.commands.v1`, served by the daemon

| Service.RPC | Direction | Purpose |
|---|---|---|
| `CommandService.Execute` | unary | run one command: `ExecuteRequest` → `ExecuteResponse` |
| `CommandService.ListCommands` | unary | the registry: `ListCommandsRequest` → `ListCommandsResponse` |

| Message | One line |
|---|---|
| `ExecuteRequest` | `command_id`, `arguments_json`, `project_id`, `idempotency_key`, `dry_run`, `acting_plugin_id` (only the owner may set it, a UI plugin host acting for the owner; narrows the principal to that plugin's grant and journals it as `plugin:<plugin_id>`. `execute_command` refuses a non-empty value from any other principal (a scoped token, a plugin's job token, a node) with `RRS-C1005`, its scope shown as `owner`, before it looks the command up and in a dry run too, so a token can't run, or make a token, as a plugin; 8.2 "Token creators and revocation") |
| `ExecuteResponse` | `ok`, `result_json`, `job_id` (set for job commands), `repeated Diagnostic diagnostics`, `journal_id` |
| `CommandDescriptor` | `command_id`, `title`, `summary`, `section`, `scope`, `undoable`, `kind` (SYNC/JOB/STREAM), `stability` (`Stability`), `arguments_type`, `result_type`, `arguments_schema_json` (JSON Schema of the arguments: palette forms, CLI flags, MCP `inputSchema`), `result_schema_json` (MCP `outputSchema`), `default_shortcut`, `basic` (shown in Basic mode), `plugin_id`, `experimental` (gated behind `plugins.experimental_apis`), `since_version` |
| `ListCommandsRequest` / `Response` | `section` (a filter; empty lists every section) / `repeated CommandDescriptor commands` |
| `CommandKind` | `SYNC`, `JOB`, `STREAM` (values `COMMAND_KIND_SYNC` …, 4.1's prefix rule) |

File `command_service.proto`. Golden messages: `fixtures/proto-golden/commands/`, plus `without_stability/CommandDescriptor` (a descriptor from a daemon that predates `stability`: it decodes as `STABILITY_UNSPECIFIED`, which readers treat as `PREVIEW`). **Rust gets no tonic code for `CommandService` or `EventService`:** the daemon serves both as Connect with prost alone (control-plane layout 8.4, 11.3), so `buf.gen.yaml` leaves them out of the tonic plugin; Python and JavaScript get their usual service stubs and descriptors.

The principal is never in the request. The daemon derives it from the cookie, token, socket peer or plugin job token. `acting_plugin_id` can only remove rights, and only the owner may send it.

### 4.3 `rastai.events.v1`

| Service.RPC | Direction | Purpose |
|---|---|---|
| `EventService.Subscribe` (daemon) | server stream | `SubscribeRequest{after_bus_sequence, event_types[], subject_ids[]}` → `stream BusEvent` |
| `EventService.ListEventTypes` (daemon) | unary | → `repeated EventTypeDescriptor`, core and plugin event types |

| Message | One line |
|---|---|
| `EventRecord` | one event-log record (section 7.1) |
| `BusEvent` | the daemon's fan-out envelope to UIs (section 7.2) |
| `EventPayload` | `oneof payload`: one field per event type, named after it with the dot as an underscore (`job_state_changed`), plus `plugin_event` (`PluginEventPayload`). `EventRecord.payload` and `BusEvent.payload` are both this message, so a new event type is added once and the daemon passes a logged payload to the bus as is. A new payload takes the next free field number |
| `EventTypeDescriptor` | `event_type`, `event_class`, `payload_type` (the payload message's full name: `rastai.events.v1.JobStateChanged`, `rastai.common.v1.NodeTelemetry`, `rastai.events.v1.PluginEventPayload`), `emitter`, `stability`, `since_version`, `plugin_id` |
| `ListEventTypesRequest` / `Response` | no fields yet (an empty request, so fields can be added without a breaking change; node layout 3.3) / `repeated EventTypeDescriptor event_types` |
| payloads | one message per event type in section 7.3 (`JobStateChanged`, `RunMetrics`, `CheckpointSaved`, `ChatToken`, `LivePacket`, `GatewayRequestLogged`, `EgressActive`, ...), plus `PluginEventPayload{plugin_id, schema, payload_json}` for plugin-defined events. The M1 payloads are in the table below. The M2 payloads (`DownloadProgress`, `DownloadFinished`, `EgressActive`, `SelfTestStarted`, `GpuSelfTestBegun`) are in the 4.9 table with the other wire messages the layout docs name; each later milestone's contract PR adds its payloads to this table, or to 4.9 when it names them in a layout doc |

Files `event_service.proto`, `event_record.proto` and `payloads.proto`. Golden messages: `fixtures/proto-golden/events/`, plus `without_stability/EventTypeDescriptor`. The ids of an event's subject are on the envelope (`EventRecord.run_id` and `job_id`, `BusEvent.subject_id`); a payload repeats an id only where it is listed below. A state change names its two states `from_state` and `to_state`, never `from` and `to`, because `from` is a Python keyword.

**M1 payloads** (`payloads.proto`):

| Event type | Payload message | Fields |
|---|---|---|
| `job.state_changed` | `JobStateChanged` | `job_id`, `from_state`, `to_state` (`JobState`), `reason` (e.g. `preempted`), `optional int32 exit_code` (set only once the process exited, since 0 is a real code), `Diagnostic diagnostic` |
| `job.progress` | `JobProgress` | `float fraction` (0 to 1), `message`. Also a `LiveEvent` payload (4.9) |
| `job.log_line` | `JobLogLine` | `stream` (`LogStream`: `LOG_STREAM_STDOUT`, `LOG_STREAM_STDERR`), `text` (one line without its ending). Also a `LiveEvent` payload (4.9) |
| `run.state_changed` | `RunStateChanged` | `reason` (e.g. `stopped`), then `oneof state { RunState run_state; EvalRunState eval_run_state }`: a training-style run moves through 9.5, an eval run through 9.6 |
| `run.metrics` | `RunMetrics` | `uint64 step`, `map<string, double> values` (metric names in 15.7) |
| `run.tags_changed` | `RunTagsChanged` | `run_id`, `repeated string tags` (the whole set after the change) |
| `checkpoint.saved` | `CheckpointSaved` | `checkpoint_id` (chosen by the worker, so `rebuild-index` restores the same id and its `checkpoint_of` row, 8.2), `uint64 step`, `folder` (relative to the run folder), `map<string, string> file_hashes` (file name → `blake3:<hex>`), `is_best` |
| `artifact.created` | `ArtifactCreated` | `artifact_id`, `kind` (15.7), `content_hash`, `uint64 size_bytes`, `home_node_id`, `repeated ArtifactParent parents` |
| (part of `artifact.created`) | `ArtifactParent` | `id` (the lineage row's `from_id`), `relation` (8.2) |
| `pin.changed` | `PinChanged` | `subject_kind` (`run`, `checkpoint`, `artifact`), `subject_id`, `pinned` |
| `node.heartbeat` | `rastai.common.v1.NodeTelemetry` | the telemetry sample as it is (4.1); no message of its own |
| `node.state_changed` | `NodeStateChanged` | `node_id`, `from_state`, `to_state` (`NodeState`) |
| `document.changed` | `DocumentChanged` | `document_id`, `content_hash`, `uint64 undo_position` (`undo_steps.position`) |
| `command.finished` | `CommandFinished` | `journal_id`, `command_id`, `principal` (`<kind>:<id>`, 6.3), `ok`, `code` (the first error's catalog code; empty when `ok`) |
| `plugin.state_changed` | `PluginStateChanged` | `plugin_id`, `from_state`, `to_state` (`PluginState`), `Diagnostic diagnostic` |
| `diagnostic.reported` | `DiagnosticReported` | `Diagnostic diagnostic`, `subject_id` |
| a plugin's event type | `PluginEventPayload` | `plugin_id`, `schema` (the payload's type name in the plugin's `types.json`), `payload_json` |

**A oneof comes last in its message, field numbers included.** prost writes a oneof after the message's other fields; buf, Python and protobuf-es write in field-number order. Only with the oneof last do all three give the same bytes, which the goldens require (`RunStateChanged`). Map entries are written in key order: Python and buf sort them, and `buf.gen.yaml` gives prost `BTreeMap` (`btree_map`).

### 4.4 `rastai.node.v1`

**`NodeService`**, served by every node; the daemon is the client.

| RPC | Direction | Purpose |
|---|---|---|
| `Handshake` | unary | `protocol_version` (integer, starts at 1), `capabilities[]` (8.6), `app_version`, signed challenge both ways (`daemon_id`, `daemon_nonce`, `sent_unix_ms`, `daemon_signature`; response `node_signature`), `hub_socket_path`, `tokenization_overrides[]`; returns `node_id`, `HardwareProfile`, session token |
| `GetHardware` | unary | current `HardwareProfile` and `NodeTelemetry`, and `environments[]`: every `EnvironmentInfo` the node can run jobs in on that hardware, ready or not (M2-19, below) |
| `EnsureEnvironment` | server stream | `EnsureEnvironmentRequest` (`environment_id`, `lock_hash`, `plugin_id` and `plugin_version` for a plugin env) → `stream EnsureEnvironmentEvent`, a oneof of `EnvironmentProgress` and `EnvironmentInfo`: a `uv sync` from the lockfile, progress first and the info last (M2-16) |
| `StartJob` | unary | `JobSpec` → `JobInfo` (Python jobs and node-native jobs) |
| `SignalJob` | unary | `SignalJobRequest{job_id, signal, sandbox_id, arguments_json}`; one meaning per signal (`JobSignal` table below); `sandbox_id` + `{"action": "hold" \| "step" \| "release"}` target one sandbox with `STEP` |
| `ListJobs` | unary | snapshot of all jobs, for reconciliation after a reconnect |
| `WatchRunEvents` | server stream | `run_id`, `after_sequence` → `stream EventRecord` (tails `events.log`; the daemon's `after_sequence` is the ack). The stream ends once the run's writer is gone and its last whole frame was sent. A damaged log (`RRS-S2002`, `RRS-S2003`) or one that can't be read (`RRS-S0006`) ends it after the records before the damage with the node's report: a `diagnostic.reported` record about the run with `sequence` 0, which no log record has, so it is never indexed or acknowledged as one. A `run_id` that isn't a run id gets only that report, with `RRS-C0002` |
| `WatchLive` | server stream | `stream LiveEvent`: tokens, live packets, peek steps, log lines, progress, egress reports |
| `RequestLease` / `ReleaseLease` / `ListLeases` | unary | VRAM leases (section 9.4); `RequestLeaseRequest{gpu_index, vram_bytes, lease_class, holder_job_id, optional bool may_reclaim_evictable}` |
| `LoadModel` | server stream | `model_ref`, `runtime`, `gpu_indices`, `dtype`, `lease_class` → `stream ModelLoadProgress` |
| `UnloadModel` | unary | release the model and its lease |
| `Generate` | server stream | `GenerateRequest` → `stream GenerateEvent`; the node routes to the Inspectable worker or llama-server |
| `ForkSession` / `CloseSession` | unary | branch a generation session at a token index / free its cache |
| `SetInterventions` | unary | `SetInterventionsRequest{session_id, interventions_json}` (an `InterventionSet`, section 5.2) |
| `FetchTensor` | server stream | full tensor for an observation point and token range (Psychology zoom), as `TensorChunk`s, capped at 64 MiB per request |
| `HandleCommand` | unary | `HandleCommandRequest{plugin_id, CommandCall call}`: forward a plugin command to that plugin's Python module |
| `PutFile` | client stream | resumable upload: `FileChunk{path, offset, bytes}` → `FileStat{hash}` |
| `GetFile` | server stream | resumable download from `offset` |
| `StatFile` | unary | size and BLAKE3 hash |
| `UpdateNode` | client stream | signed binary for self-update |

**`SandboxService`**, served by the node.

| RPC | Direction | Purpose |
|---|---|---|
| `CreateSandbox` | unary | `SandboxSpec{image, caps (SandboxCaps), network_hosts[], labels}` → `SandboxInfo` |
| `ExecInSandbox` | bidi stream | `ExecFrame`s for one command |
| `PauseSandbox` / `ResumeSandbox` | unary | step mode |
| `RemoveSandbox` | unary | stop and delete (`SandboxIdRequest`) |
| `ListSandboxes` | unary | includes orphans found by label |

**`NodeHubService`**, served by the daemon; nodes are clients.

| RPC | Direction | Purpose |
|---|---|---|
| `Heartbeat` | unary, every 5 s and at once on any job, lease or model change | `node_id`, `NodeTelemetry`, `JobInfo[]`, `Lease[]`, `ModelInfo[]`, `SandboxInfo[]`, `tokenization_overrides_hash`; the response carries `tokenization_overrides[]` when the hash differs; three missed → `unreachable` |
| `ExecuteCommand` | unary | a plugin module or job runs a command; the daemon applies the plugin principal and its scopes |
| `GatewayGenerate` | server stream | `GatewayGenerateRequest`: generation through the daemon's gateway (API adapters, models on other nodes) |
| `GetSecret` | unary | short-lived value for a named purpose (`hf_download` from M2; `hf_upload`, `adapter:<name>` and `mysql:<connection_name>` with their milestones); cloud and archive credentials never leave the daemon |

| Message | One line |
|---|---|
| `JobSpec` | `job_id`, `run_id`, `kind` (`JobKind`, section 9.1 list), `environment_id`, `entry` (`<module>:<function>` for a plugin module, if any), `arguments_json`, `ResourceRequest`, `network_hosts[]`, `data_policy`, `checkpoint_policy_json`, `plugin_id` |
| `JobInfo` | `job_id`, `run_id`, `kind`, `state`, `pid`, `process_group_id`, `started_unix_ms`, `exit_code`, `Diagnostic last_error`, `DownloadFinished download_finished` (a `download` job's outcome once it has ended; below) |
| `JobKind` | the kinds of 9.1 as an enum, `SERVE_INSPECTABLE` … `SERVE_FAST`, plus `DAEMON_TASK` (runs inside the daemon, never reaches a node) |
| `Lease` | `lease_id`, `gpu_index`, `vram_bytes`, `lease_class`, `holder_job_id`, `state`, `granted_unix_ms` |
| `GenerateRequest` | `session_id`, `model_ref`, `runtime`, `prompt_token_ids[]`, `SamplingSettings`, `max_new_tokens` (0 = prefill only), `stop_token_ids[]`, `LensRequest` (`mode` OFF/SUMMARY/ALL_POSITIONS; layers; SAE ids; top-k), `interventions_json` (an `InterventionSet`; empty for none), `pin_attention_kernel`, `return_logprobs` |
| `SamplingSettings` | `temperature`, `top_k`, `top_p`, `repetition_penalty`, `seed` |
| `GenerateEvent` | oneof `TokenEvent{token_id, logprob, top_alternatives[] (TokenAlternative)}`, `LivePacket`, `GenerateFinished{reason, token_count, tokens_per_second, baseline_tokens_per_second, gateway_log (GatewayLogEntry), Diagnostic}` |
| `LivePacket` | per token: `token_index`, `entropy`, top-k final guesses, per-layer logit lens top-k, top attended positions per head and layer, top-k SAE features per SAE, `expert_choices[]{layer, expert_indices[], gate_weights[]}` (about 8.3 KB; spike) |
| `ModelLoadProgress` | `state`, `fraction`, `message`, `Diagnostic` |
| `ModelInfo` | the loaded model's ref, runtime, state, GPUs, lease, `engine_build` (`llama-server <build>`; empty for Inspectable) |

**What a job's `_json` fields hold.** `JobSpec.arguments_json` and `checkpoint_policy_json` are strings to protobuf, so each job kind's shapes are named here, in the contract PR of the task that builds the kind. A `train` job (M1-46): `arguments_json` is a `TrainJobArgs` (6.5) as JSON: the `train.start` arguments the run was started with (`start_arguments`), the daemon's `TrainingPlan` (`plan`), the run's `max_steps` and its `seed` (run.json `seed`). `checkpoint_policy_json` is the run's `training.checkpoint` settings section as the daemon resolved it for the node the job runs on (a `SettingsCheckpoint`, 11.2: `keep_last`, `interval_minutes`, `preemption_budget_seconds`; training-evaluation flow 5.1 halves the interval on a paired SSH node); a key it leaves out takes its 11.2 default, and empty text means every default. Neither holds a path the worker would look up or a secret: paths are on the node, and the worker reads nothing else to set the run up (python layout 1.4 rule 3). A `train` job whose `arguments_json` isn't a `TrainJobArgs`, or whose `checkpoint_policy_json` isn't a `SettingsCheckpoint`, fails with `RRS-J2001` before it trains.

**`EnsureEnvironment`** (M2-16). The node is the only process that runs uv, and only here (node layout 7.6; platform flow 1.3; designer flow C4). The request names the environment and its lock: an empty `environment_id` means the one the node picks from its hardware (node layout 7.6's table), and an empty `lock_hash` means the lock the node ships. The node finds its bundle beside its own executable (8.1 `<data>/bin/`: `uv`, `envs/environments.json`, `envs/<environment_id>/pyproject.toml` and `uv.lock`); `uv` may also come from `PATH`, and either way its SHA-256 must be the one `deps/engines/uv.json` pins for the node's build target, checked before every sync (`RRS-H2001` otherwise). Refusals come as the stream's one item, a progress with the `Diagnostic`, before anything is written: a `plugin_id` is `RRS-H0003` until plugin environments land (M8); an environment id the node doesn't ship or that has no lock, one its hardware can't use (only `cpu`, the picked environment, and `cuda126` where `cuda13` is picked; never `rocm` on a gfx target `environments.json` doesn't list), and a `lock_hash` that isn't the BLAKE3 of the node's own `uv.lock` are `RRS-N0004` naming the environment. A folder `<data>/envs/<environment_id>-<lock_hash12>/` whose `.rastai-ready` marker holds this lock hash is reused without running uv: one `ready` progress, then the `EnvironmentInfo`. Otherwise the node kills a uv left running by an earlier node process (from its sync record, 8.1), deletes the folder without a marker, checks the free disk for the environment's expected download (`expected_download_gib`; an environment not measured yet counts as the largest measured locked one) plus `storage.free_space_margin_bytes` (`RRS-S3001`, and uv never starts), then runs uv with a fixed argument list and an environment built from an allowlist (never `HSA_OVERRIDE_GFX_VERSION`). The first progress is `resolving`, with the expected download in its `message`; uv's stderr lines (untrusted text, cut to one line of printable characters) become `resolving`, `downloading` and `installing` progress; then `verifying` while `<env>/bin/python -I -m rastai_worker check` runs (15.2), and `ready` once the marker is written (15.8), then the `EnvironmentInfo` with `ready` true. A failure is the last item: a progress whose `state` is the step that failed and whose `Diagnostic` says why (`RRS-H2002` a platform the lock can't install on, `RRS-H2004` any other sync failure, `RRS-H2005` a hash mismatch, `RRS-S3002` a full disk, each of which deletes the folder then, or, when it can't be deleted then, by the next ensure; `RRS-H2003` a failed or unreadable check, which keeps the folder for `rastai doctor --bundle` and writes no marker). Two calls for the same environment wait on one lock in the node: one that has to wait first gets a `resolving` progress saying so, then finds the marker. uv's lines are progress the node drops when the daemon reads too slowly to take them (uv is never made to wait on the stream); the step uv ended in is always sent. A daemon that drops the stream stops the sync: uv's process group is killed and no marker is written.

**The node-native `download` job** (M2-17). `arguments_json` is a `ModelDownloadArgs` (6.5) as JSON: the repository (`model_ref`, a Hugging Face repository id), the `revision`, the `commit` the daemon's plan resolved it to (M2-19, below), and the plan's `files` by `name`. The node fetches repository files only: a `files` entry with a `url`, or `headers_only`, fails the job at once with `RRS-N0004` until the task that builds them lands, and an `arguments_json` that isn't a `ModelDownloadArgs` fails it with `RRS-J2001`. `environment_id`, `entry` and `checkpoint_policy_json` are empty, because the job runs inside the node, in no environment. `run_id` names the folder `runs/<run_id>/` that holds the job's `job.json`; the job writes no `run.json` and no `events.log`. That run is the download's own, never a train or eval run's folder, and sending the same download again on the same run id replaces its `job.json`. The job asks `GetSecret` for `hf_download` before its first request to the Hub and again whenever the value it holds expires within a minute, and sends the value to the Hub only. An answer is definitive: an empty `value` (nothing saved, or with `RRS-S4005` or `RRS-S4006`) or a `Diagnostic` (those two, or a refusal, `RRS-S4007`) means no token, and the job asks no more; an answer with a `Diagnostic` is no token even if it carries a value, which is discarded, and the job keeps the first such code as the note on its outcome. A call that fails or times out is no answer: the request at hand goes without a new token, a held token that hasn't expired is still used, and the job asks again before a later request to the Hub, no more often than every 30 seconds. Its progress goes out as `download.progress` and its connections as `egress.active` (`hf_download` to the Hub, `hf_cdn_download` to the CDN host) on `WatchLive`. Once the job has ended, `JobInfo.download_finished` holds the `download.finished` payload, carried in every heartbeat and `ListJobs` like the job's state (7.3), and the daemon writes `download.finished` from it into its own log (M2-19 indexes it into `models`): `model_ref` the repository, `revision` the commit the download resolved to (the requested revision when it failed before the listing), `ok`, `size_bytes` the files' total, `model_hash` the 8.6 hash over the downloaded `.safetensors` files (empty on a failure, when there are none, and when they can't be read as safetensors), `fetched_every_file` true when the job fetched every file from its first byte (none already complete in the cache, none resumed from a partial file; M2-19, 8.2), `license` and `gated` from the Hub answer that fixed the commit (M2-19: `gated` true when that answer's `gated` is anything but `false`; `license` the model card's `cardData.license`, a list joined with ", ", cut to 256 bytes of printable characters; both empty or false when the job failed before that answer), and the `Diagnostic` (the reason when `ok` is false; on a success the note: the safetensors reader's code when the hash couldn't be made, else `RRS-N3010` when a file waited for another program's lock, else the GetSecret code above, else unset). On a success the `Diagnostic` is a note by the proto's own definition, and `RRS-S4005`, `RRS-S4006`, `RRS-S4007` and `RRS-S0006` there each report a real fault the user should fix, so they stay; this differs from a command's success reply, which never carries the code of its normal answer (the M2-18 ruling, which still holds). It is unset on a job refused at `StartJob` and on one a restarted node ended. Signals: `CANCEL` and `KILL` stop the transfer at once and end the job `cancelled`, `TERMINATE` the same with reason `preempted`; the partial file stays for a later job to resume. `STOP`, `PAUSE`, `RESUME`, `CHECKPOINT_NOW` and `STEP` are not delivered (`RRS-J0004`). A restarted node that finds a `download` job's `job.json` without a final state ends that job `failed` with `RRS-J3007` (9.1): the transfer ran inside the node and died with it, nothing it wrote is lost, and a new job with the same arguments resumes from the `.incomplete` files. `RRS-J3004` keeps its meaning, a job the daemon itself resubmitted (M2-19 for downloads, below). A download a signal stopped during its final hash ends `ok: false` although every file is complete in the cache, so `ok: false` never means "nothing is in the cache".

**A download from the daemon's side** (M2-19). `model.download` (6.6) submits the job; the rules here are the daemon's half of the paragraph above. "New code" marks a rule today's daemon or node doesn't follow yet: code part A builds those for downloads, code part B for `daemon_task` jobs and environments.
- **Its own run id.** Every `model.download` that starts a job takes a new `run_` id (8.6), never a train or eval run's and never one a client names, so the run folder holds only the download's files: the daemon's `job_spec.json` and the node's `job.json`. The daemon writes no `run.json`, no `runs` row and no `events.log` for it, and starts no run tail. Its `jobs` rows are written and moved as 8.2 says ("Job rows without a run row"); they are not rebuilt from run folders.
- **The spec survives a restart.** A job with no `run.json` keeps its `JobSpec` in `runs/<run_id>/job_spec.json` (8.4): the spec as protobuf JSON (`job_spec_to_json`) and nothing else, written by the daemon atomically like a settings file (11.1) before the job's `jobs` row, which `submit_job` writes `queued` as for any job. The file names the run's current job: the launch reads the spec back from it, as it reads `run.json` for a run, and refuses one whose `job_id` isn't the row's (`RRS-C0002`, the job fails unlaunched). `JobSpec`: `kind` `download`, the new `run_id`, `arguments_json` a `ModelDownloadArgs` with the repository, `revision` the revision the caller asked for (empty for the default branch), `commit` the commit the plan resolved it to, `files` the plan's file names and `headers_only` false; `environment_id`, `entry`, `checkpoint_policy_json` and `plugin_id` empty; `data_policy` the user-level `privacy.data_policy`; no `network_hosts` (the node's downloader has its own egress tags).
- **The job fetches the planned commit and writes the asked-for ref** (new code in the node). With `commit` set, the node lists `GET /api/models/<repository>/revision/<commit>?blobs=true` (built only by the downloader's `listing_path` and `percent_encode`), refuses a listing whose `sha` isn't `commit` with `RRS-N3016` before any file request, fetches the files the plan sized, and writes `refs/<revision>` (`refs/main` when `revision` is empty) holding `commit` last, as it does today; a `revision` that is itself a commit writes no ref. So a branch that moved after the plan can't change what the job fetches, and after the First Run downloads `google/gemma-3-1b-it` at the default branch, `model.inspect hf:google/gemma-3-1b-it` reads `refs/main`, finds that commit's snapshot and answers it. Without `commit` (a spec from before M2-19) the node lists at `revision` as before.
- **Progress and the end reach clients through the daemon.** The daemon keeps one `WatchLive` stream open per connected node (opened again after a reconnect) and publishes each `DownloadProgress`, `EgressActive`, `JobProgress` and `JobLogLine` payload as its ephemeral bus event (`download.progress`, `egress.active`, `job.progress`, `job.log_line`; 7.3), with `subject_id` the `LiveEvent`'s `job_id` and `source` `node:<node_id>`; ephemeral events may be dropped (7.1). The job's states arrive in heartbeats as for any job and become `job.state_changed` records (9.1).
- **`download.finished` is written at least once per job, before its final state.** When the daemon records a `download` job's move to a final state from a heartbeat or `ListJobs` (under `Scheduler.job_state_lock`, nodes/reconcile.rs) and the `JobInfo` carries `download_finished`, it first appends that payload as a `download.finished` record to its own log (`record_daemon_event`, 7.1; `job_id` the job, `run_id` the download's run), then the `job.state_changed` record. A crash between the two leaves the job's row live, so the next snapshot records both again: a second `download.finished` for the same job is possible, its index is idempotent (8.2) and consumers key on `job_id`. `download_finished` is unset for a job refused at `StartJob` and for one that ended with its node (`RRS-J3007`); such a job gets no record.
- **The payload is untrusted and checked whole first** (new code). A remote node (M9) or a faulty one can send anything, so before the record is written the daemon checks every field, and a payload that fails a check is logged as a warning (the field name, never its value) and gets no record: `model_ref` is the repository of the job's own `arguments_json`, in the same case; on `ok`, `revision` is the spec's `commit` (or, for a spec without one, a 40-hex commit); `model_hash` is empty or `blake3:` and 64 lowercase hex; `size_bytes` is at most the plan's `size_bytes` while the daemon that made the plan still runs (it keeps the total beside the spec in memory), and after a daemon restart at most 2^50 (1 PiB): `job_spec.json` holds the `JobSpec` and nothing else, so the planned total isn't on disk, and the looser bound is acceptable because `size_bytes` only goes into the record and the `models` row as a number to show; no allocation, path or limit is derived from it, and a later download of the same commit writes the true total again; `diagnostic.code`, when set, is a code of the catalog (10.3) and its `reason` at most 4 KiB. `license` is cut again to 256 bytes with control characters and the bidirectional overrides U+202A–U+202E and U+2066–U+2069 removed, and `gated` is a bool by type. `fetched_every_file` is a bool by type, true only with `ok`, and untrusted like the rest: the daemon accepts a true value only when the plan it made for that job found nothing of the repository's files in the cache (`download_bytes` equal to `size_bytes`: no complete blob and no partial file), and treats it as false for a job whose plan it no longer holds (after a daemon restart). So a node that lies can't replace a stored hash in the normal case, and the way out of 8.2 still works, since a deleted cache folder makes such a plan. For the flag to be honest, part A makes the node count a file resumed from its `.incomplete` partial as not fetched from its first byte (today's `BlobStatus.fetched` is true for a resumed file). A hash that differs from the one `models` holds for that commit is no refusal: the record is written, and 8.2 decides which hash the row keeps (with the warning `RRS-M2010` when the stored one stays).
- **What the node reports after a restart** (new code in the node). The node saves a download's `download_finished` and `last_error` in its final `job.json` (8.4) when the job ends. At start, a `download` `job.json` that already has a `final_state` is entered in the job table as that final job (never signalled, never run), so `ListJobs` lists it with its state, `last_error` and `download_finished`; one without a `final_state` is ended `failed` with `RRS-J3007` as before and saved the same way. So a download that finished, failed or was cancelled while the daemon was down is reported as what it was, not as `RRS-J3002`. Since download run folders are never removed yet (change entry M2-19, open item), a restart enters at most `ENDED_JOBS_KEPT` (256) of these final download jobs, the newest first by `started_unix_ms`, so the start and `ListJobs` stay bounded; an older one isn't listed, which is harmless because its row is final or was never written.
- **A cancel is recorded once the node has taken it** (new code). `job.cancel` of a `running` download sends `SignalJob CANCEL` as today, and only when the node answers that it took the signal does the daemon record `running → stopping` (an existing 9.1 move), under `Scheduler.job_state_lock` and only if the row is still `running` then (a heartbeat may already have recorded the job's end, and a final row never moves), before it answers the command. A cancel the node refuses (`RRS-J0004`) or that never reaches it (a link code) records nothing: the command fails with that code, the row stays `running`, and a later `RRS-J3007` is a real failure and is resubmitted. A `starting` download is cancelled the way `job.cancel` cancels any `starting` job today: the signal is sent and the daemon records nothing, so the node's next report moves the row (`starting → cancelled`, or `running` and then the node's `stopping`); 9.1 gains no `starting → stopping` move. When a row the daemon recorded `stopping` then ends `failed` with `RRS-J3007`, or vanishes from a full `ListJobs`, the daemon records it `cancelled` with no diagnostic and the reason "cancelled; the node stopped before the job ended": the user asked it to stop and the node took the request, so it is never sent again, and the row doesn't show `RRS-J3007`'s resend fix. The one window left is a daemon killed between the node taking the signal and the `stopping` record: the row is still `running`, so the download is sent again once more, and the user cancels it again (crash table).
- **Launches wait for the node's job list** (new code; flows/platform.md 5.1). After each connect the daemon calls `ListJobs` and records the snapshot (`reconcile_node`); until that snapshot is recorded the node isn't ready for launches, so the scheduler launches nothing on it and resubmits no download of it. A `ListJobs` that fails is tried again on each scheduler pass (every 5 s, or sooner when woken), and the node stays closed to launches until one succeeds; heartbeats still move the jobs they carry. So a job that ended while the daemon was down is never started again under its old id, and a launch never races the snapshot that would mark it vanished.
- **Resubmission after a node restart** (9.1; kill -9 row 4 of flows/platform.md 6.5; new code). On each scheduler pass, under `Scheduler.launch_lock` and then `Scheduler.job_state_lock` (the order the cancel takes), the daemon looks only at runs that have a `jobs` row of kind `download` (so a first `model.download` that died between its `job_spec.json` and its row is never sent), and resubmits one when all of these hold: every `jobs` row of the run is final; the job `job_spec.json` names (the run's current job) has a row that is `failed` with `RRS-J3007` or `RRS-J3002` (a `stopping` job was recorded `cancelled`, above, so it never qualifies); the run has fewer than 4 `jobs` rows (so a download is sent again at most 3 times on its own); the node is ready for launches (above); and no live `download` job on another run matches it by step 8's rule (6.6: same repository, commit and file set). While such a match is live the lost run is skipped and its job stays as it is (`failed`, `RRS-J3007` or `RRS-J3002`); once the match has ended, a later pass resubmits it if it still qualifies, and the new job fetches only what the cache still lacks. The steps: (1) `job_spec.json` is rewritten with a new job id; (2) the new job's `jobs` row is written `queued`; (3) a `diagnostic.reported` record with the info `RRS-J3004` goes to the daemon log, `subject_id` and `{job_id}` the job that was lost. A pass that finds `job_spec.json` naming a job with no row (a crash after (1)) does (2) and (3) for it, so a crash anywhere adds at most the one job and can lose at most the note; the decision uses no clock and no id order. A cancelled job and one that failed with any other code are never resubmitted. Past the limit the last job stays `failed` with `RRS-J3007`, whose fix says Rastai tries 3 times unless the same download is already running; the run's three `RRS-J3004` notes and its 4 jobs in `job.list` show the tries.
- **When `RRS-J3006` can still arise.** The rules above stop the daemon from sending a run's job while it knows of a live one, but a daemon-written end can be wrong (a job a remote node's full snapshot left out while it still ran, M9). The node then refuses the new job with `RRS-J3006`, which fails it (`queued → failed`, never resubmitted, since `RRS-J3006` isn't a resubmission code); the node's check stays as the backstop, and nothing in this paragraph makes it removable. The running job's later reports change nothing, because a final row never moves (9.1); its files are in the cache, and a `model.download` of the same commit fetches nothing and records its hash.
- **Crash windows** (each checked against the rules above; "daemon" includes its embedded node, which dies with it):

  | Daemon or node stops … | After the restart the node reports | The daemon records | Sent again? |
  |---|---|---|---|
  | after `job_spec.json`, before the `queued` row | nothing (no job) | nothing; the folder stays (change entry M2-19, open item). An index rebuild would read its `job_spec.json` and enter the job `queued` (8.2), so it then runs: the user did ask for it | no; the user's command got no answer |
  | with the row `queued`, not launched | nothing | launches it once the node's snapshot is recorded | it is launched, not resent |
  | after `StartJob`, before the node wrote `job.json` | nothing | `failed`, `RRS-J3002` from the full snapshot | yes |
  | while the transfer runs | `failed`, `RRS-J3007` (no `download_finished`) | `failed`, `RRS-J3007` | yes, up to 3 times |
  | after the job finished or failed on its own, before the daemon recorded it | the final state with its `download_finished` | `download.finished`, then the final state | no |
  | after the node took `SignalJob CANCEL`, before the daemon recorded `stopping` | `cancelled` (the cancel finished) or `failed`, `RRS-J3007` | `cancelled`, or `failed`, `RRS-J3007` | only in the second case, once; the user cancels again |
  | after the daemon recorded `stopping` | `cancelled` or `failed`, `RRS-J3007` | `cancelled` (no diagnostic) | no |
  | after a cancel the node refused (`RRS-J0004`) or never got | `failed`, `RRS-J3007` | `failed`, `RRS-J3007` (the row stayed `running`) | yes |
  | after the node ended a cancel, before the daemon recorded it | `cancelled` | `cancelled` (with `download.finished`, `ok: false`) | no |
  | between `download.finished` and the final `job.state_changed` | the final state with `download_finished` again | `download.finished` again (idempotent), then the final state | no |
  | during a resubmission, between steps (1), (2) and (3) | the lost job, final | the pass finishes the steps | once |
  | a standalone node only (the daemon keeps running) | as the rows above, after its reconnect | as above | as above |
  | after the node finished, with its `job.json` deleted by hand | nothing | `failed`, `RRS-J3002` | yes; the new job fetches nothing, hashes and records `download.finished` |

**`EnsureEnvironment` from the daemon** (M2-19). `GetHardwareResponse.environments` holds one entry per `environment_id` (new code in the node): the environment the node would run a job of that id in, exactly as `environment_folder` picks it. For each environment `environments.json` ships for a backend the node can use (`usable_environment_ids`, node layout 7.6), the entry is the node's uv folder when it has a `.rastai-ready` marker with the bundle's lock (`ready` true, its `lock_hash` the BLAKE3 of the bundle's `uv.lock`, and `path`, `python_version`, `torch_version`, `size_bytes`); else a folder the node's starter named for that id (`JobOptions.environments`, such as the developer's `<data>/envs/cpu-dev`) whose name isn't uv-shaped (`ready` true, `lock_hash` empty, `path` that folder); else `ready` false with its `lock_hash` and `expected_download_bytes`, the other fields empty or 0. A named folder for an id the bundle doesn't ship is its id's one entry, `ready` true. **Which folder runs an id's jobs** (M2-19, new code in part B, which supersedes the M2-16 rule of 8.1 for uv-named folders): the node's uv folder for the bundle's current lock when its marker holds that lock; else a developer-named folder (one whose name isn't `<environment_id>-<12 lowercase hex>`, such as `cpu-dev`), the first in byte order of the names when the starter named several; else none, and a job of that id is held (`RRS-H2006`) or refused (`RRS-N0004`) as below. A uv-shaped folder of any other lock is never used and never listed, even with its own complete marker: it holds an older bundle's packages, and running a job there while the entry says `ready` with an empty `lock_hash` would hide that. So a folder a sync that failed or was killed left is never ready and never listed, and after a kill mid-sync the entry is `ready` false and the First Run offers the install again. The daemon's `local_environments` and the node's `environment_folder` apply this one rule (part B moves both to it); M2-16's tests that a uv-named folder with its own marker is an environment (`a_uv_named_folder_is_an_environment_only_with_its_own_marker` in `crates/rastai-node/src/environments.rs`, the `is_usable_named_environment(&marked)` assertion, and the second half of `a_uv_named_folder_without_its_marker_never_runs_a_job` in `crates/rastai-node/tests/environments.rs`) change with it: such a folder of an older lock no longer runs a job. `system.env.install` (6.6) runs `EnsureEnvironment` as a `daemon_task` job (9.1): the daemon holds the stream, turns each `EnvironmentProgress` into an ephemeral `job.progress` (fraction, and the state and message as one line), records the job `succeeded` on the `EnvironmentInfo` with `ready` true and `failed` with the last progress's `Diagnostic`, and a stream that ends without either is `failed` with `RRS-N2002`. `job.cancel` of the job drops the stream, which stops uv (4.4 above), and records it `cancelled`; the next ensure deletes the folder without a marker (kill -9 row 5).

**`daemon_task` jobs are the daemon's own** (M2-19, new code in part B). A `daemon_task` row is written by the command that starts the task with `kind` `daemon_task`, `run_id` empty and `node_id` the node it acts on, for display only. It is written `starting`, and the daemon records `starting → running` (an existing 9.1 move) once the task's call is under way, here when `EnsureEnvironment`'s stream has opened; the end is `succeeded`, `failed` or `cancelled` from `running`. The daemon's code that follows node jobs selects rows by kind and skips `daemon_task`: the scheduler's queue never launches one, `reconcile_node` never compares one with a node's `ListJobs`, and `mark_running_jobs_lost` never marks one `lost` when its node's link drops (the task's own call reports that). So no `node_id` can make any of them take it. Its moves are recorded by the daemon code that holds the task. At start, after the store opens and before the scheduler's first pass, the daemon records every live `daemon_task` row `failed` with `RRS-J3005` (9.1): the task's stream died with the daemon, and it is never resubmitted.

**A job waiting for its environment** (M2-19, flows/platform.md 1.3; new code in part B). Before it launches a job of a Python kind, the daemon looks at the node's `GetHardwareResponse.environments`, from at most one `GetHardware` call per node per scheduler pass, made only when that node has such a job queued. A job is held when its `environment_id` (the node's `HardwareProfile.backend` when empty) has its one entry with `ready` false: it stays `queued`, with no `job.state_changed` record, since 9.1 has no move from `queued` to itself (`JOB_TRANSITIONS` in rastai-core has no loop and keeps none). The hold is carried instead by (a) a `diagnostic.reported` record with `RRS-H2006` and `subject_id` the job, appended once per hold to the daemon log, which clients see live on the bus, and (b) the scheduler's in-memory list of held jobs, which `job.list` and `job.get` read to fill `JobSummary.error_code` of a `queued` job with `RRS-H2006`. The `jobs` row's `error_code` stays `''`, as 8.2 has it for every job that hasn't failed; the index reads no new record. After a daemon restart the first pass checks every queued job again and rebuilds the list (and appends a new `diagnostic.reported` for each hold). The fix runs `system.env.install`. The daemon never installs an environment on its own: an install downloads gigabytes, so the user starts it (the First Run does, 1.1). The hold has no time limit: the job can't run until the user installs, nothing about the job decays meanwhile, a timeout would only turn a fixable wait into a failure to start again, and `job.cancel` ends it at any time; the UI shows the held job with its code and fix. A later pass launches the job once the entry is ready (a `system.env.install` job's end wakes the scheduler) and drops it from the list. An id the node doesn't list at all is still sent, and the node refuses the job with `RRS-N0004` (`queued` → `failed`), which stays its backstop for an environment that disappears between the look and the start.

**The `doctor_selftest` job** (M2-20; platform flow 1.6). The numerical self-test of a node's GPUs. Only the daemon submits this kind: for `system.doctor` (6.7) and for its automatic run below; a command whose job kind is another can't start it. One `system.doctor` call is one job and one run, and it ends, in bounded time, with a verdict for every GPU the node's environment pick can use (the walk-through below).
- **Its `JobSpec`.** `kind` `DOCTOR_SELFTEST`; `run_id` a new run of kind `doctor_selftest` (9.5) that the daemon creates (its `runs` row and `run.json`) before `StartJob`, as for `train`; `environment_id` empty (the node's pick, node layout 7.6); `entry`, `arguments_json`, `checkpoint_policy_json`, `plugin_id`, `data_policy` and `network_hosts` empty; `resources` all zero with empty `gpu_indices`. The node refuses a spec with anything else in those fields `queued → failed` with `RRS-J0001` (`{reason}` names the field) before any process starts, and the worker refuses a non-empty `arguments_json` with `RRS-J2001` (exit 2) as a second check. The node fills `gpu_indices` itself with every GPU its environment pick can use (a detected GPU of the picked backend's vendor that the pick didn't note with `RRS-H4004`), ascending by physical index, and writes that `JobSpec` into `job.json`; on a `cpu` pick the list stays empty. No lease is taken: M2 has no leases, and the self-test's largest allocation on a GPU is four 4096 × 4096 float32 matrices (A, B and the two results, 256 MiB). Whether it takes a lease from M3 on is 14 row 29.
- **Its environment.** The picked environment, ready (`EnsureEnvironment` done, its `.rastai-ready` marker present). Its `environment_id` is empty, so the daemon's hold ("A job waiting for its environment" above) reads the node's `HardwareProfile.backend` entry: while that entry is `ready` false the job stays `queued` with `RRS-H2006`, as any Python kind, and is launched once `system.env.install` makes it ready. A backend the node doesn't list at all is refused by the node, `queued → failed` with `RRS-N0004`, the backstop the hold keeps. The environment the node runs it in is the folder the M2-19 rule picks for that id (the uv folder of the bundle's current lock, else a developer-named folder); the started record names that folder's id and lock hash, empty for a developer-named one. The node spawns it as any Python job (node layout 7.4): `CUDA_VISIBLE_DEVICES` or `HIP_VISIBLE_DEVICES` from `gpu_indices`, never `HSA_OVERRIDE_GFX_VERSION` (`RRS-H4002`). The worker also refuses to test with `HSA_OVERRIDE_GFX_VERSION` in its own environment (`RRS-J2001`, exit 2): that variable makes an unsupported AMD GPU run wrong math (spike 05).
- **Launches.** A job is one or more worker processes, run one after another, each a *launch*; the job stays `running` between them, and all of them write the same run log (one writer at a time, 7.1). The first launch tests every GPU of `gpu_indices`. When a launch ends because the node killed it or because it crashed, and GPUs of the first launch's list are left without a verdict, the node starts the next launch of the same job (same job id and run, a new job token; a new process whose pid, process group and start ticks it writes into `job.json`; node layout 7.4), with `gpu_indices` set to the GPUs still without a verdict, in the same order. When every listed GPU has a verdict but the run has no `completed` record (the last GPU's launch was killed or crashed), the node starts one last launch with an empty list, which only writes `completed`. A launch after which no GPU gained a verdict (one that died or was killed before its first `hardware.gpu_self_test_begun`, or a last launch that failed) ends the job; nothing is relaunched after a cancel. So a job has at most one launch per GPU plus one.
- **What one launch does, in order** (`jobs/doctor_selftest.py`). A launch whose run log already holds this job's `hardware.self_test_started` is a follow-up: it writes no run state and no new started record, and skips step (2).
  - (1) Run state `preparing`. Before its first device call it sets `torch.backends.cuda.matmul.allow_tf32 = False`, `torch.backends.cudnn.allow_tf32 = False`, `torch.backends.cuda.matmul.allow_fp16_reduced_precision_reduction = False`, `torch.backends.cuda.matmul.allow_bf16_reduced_precision_reduction = False`, `CUBLAS_WORKSPACE_CONFIG=:4096:8` and `torch.use_deterministic_algorithms(True)` (which also keeps rocBLAS from split-K atomics, so an honest AMD GPU passes the repeat check), makes every input on the CPU from a `torch.Generator` seeded with `SELF_TEST_SEED` (20, 15.10), and computes every CPU reference (below).
  - (2) Writes `hardware.self_test_started` (7.3) with `gpu_indices` (the job's, ascending) and the `HardwareFingerprint` of 4.1 (`dtype` `float32`, `quantization` empty, `attention_kernel` `eager`, `seed` `SELF_TEST_SEED`, `deterministic` true), then run state `running`.
  - (3) Tests its GPUs one at a time in its list's order. For each: `hardware.gpu_self_test_begun` with the GPU's physical index; then an untimed warm-up on that device (its context, one matmul per dtype at the largest size and one forward, results discarded, so context creation, lazy module loading and kernel JIT are not counted against the budget); then the timed checks; then `run.metrics` with `step` = the GPU's physical index and the 15.7 `self_test.*` values, and `hardware.gpu_self_tested` with that GPU's `SelfTestVerdict`. When torch sees fewer devices than the list names, each missing one gets `RRS-H1002` with `{kernel}` `any check: PyTorch doesn't see this GPU`.
  - *First use falls inside the watchdog's window.* The warm-up comes after the begun record, so it is inside the GPU's `SELF_TEST_GPU_TIMEOUT_SECONDS` (60) window and outside its budget share. The pinned wheels carry compiled kernels for the architectures Rastai supports (SASS for CUDA, code objects for ROCm), so first use loads code, which takes seconds. A GPU whose kernels have to be compiled from PTX for longer than 60 s gets `RRS-H1003` from the watchdog; that is accepted, because such a GPU is outside the supported list.
  - (4) Writes run state `completed` and exits 0. A GPU that fails is a verdict, not a failed job.
- **The checks on one GPU, with their codes** (inputs and references made on the CPU in step (1)):
  - *Matmul.* For each dtype of `TOLERANCE_BY_DTYPE` (`float32`, `bfloat16`, `float16`) and each size `n` of `MATRIX_SIZES` (64, 1024, 4096): A and B are n × n standard-normal float32 matrices from the seeded generator, cast to the dtype. The reference is `A.double() @ B.double()` on the CPU, from the same cast values. The GPU computes `A @ B` in the dtype twice. Relative error = max |C − ref| / max |ref|, C read back as float64. The check fails with `RRS-H1001` when the relative error is above the dtype's tolerance (`float32` 1e-4, `bfloat16` 2e-2, `float16` 2e-3, platform flow 1.6), or when the two results aren't bitwise equal (`torch.equal`); `{detail}` names the dtype, the size and the measured error, or `repeat differs`.
  - *Forward.* The tiny Gemma 3 model: the config `fixtures/models/gemma3/config.json` holds (8 layers, vocabulary 96, hidden size 32), kept in the worker as the constant `SELF_TEST_MODEL_CONFIG` (a Python test checks it equals the fixture), weights standard normal × 0.5 from the seeded generator in the parameters' order, float32, eager attention, one forward of the fixed prompt `SELF_TEST_PROMPT_TOKEN_IDS` (the ids 2 to 17, 15.10). The reference is the same forward on the CPU in float32. The relative error of the logits, as for matmul, above the float32 tolerance (1e-4) fails with `RRS-H1001`, `{detail}` `forward`.
  - *Decode capture: not in M2.* Flow 1.6 captures one static decode step on the device's own stream. The capturable step is `StaticDecoder` and `capture_step_graph` (python layout 2.3), which arrive in M3; M2's static `write_at` step was never built to be captured. So in M2 the check is skipped: no GPU gets `RRS-H1004`, and a verdict says nothing about capture. M3's contract adds the check with `capture_step_graph`; a capture that fails then gives the warning `RRS-H1004` (the GPU stays usable, chat decodes eagerly there).
  - *Kernels.* Any exception while a matmul or the forward runs on the GPU (an unsupported architecture, a missing kernel, an illegal memory access) gives `RRS-H1002`, `{kernel}` naming the work (`a float16 4096 × 4096 matmul`, `the model forward pass`); that GPU's remaining checks are skipped.
  - *A dtype the GPU can't run.* Only `bfloat16` and `float16` can be left out; `float32` and the forward never can. A dtype is left out in exactly two cases. (a) Before any device work in it, torch's query says the GPU lacks it: `torch.cuda.is_bf16_supported(including_emulation=False)` false for `bfloat16` (torch has no such query for `float16`). (b) That dtype's warm-up matmul raises torch's unsupported-type error: a `RuntimeError` whose message contains one of the fixed strings of the worker constant `UNSUPPORTED_DTYPE_ERRORS`, `not implemented for 'BFloat16'` or `not implemented for 'Half'` (torch's dispatcher, a kernel with no such dtype), `CUBLAS_STATUS_NOT_SUPPORTED` or `HIPBLAS_STATUS_NOT_SUPPORTED`, and a `torch.cuda.synchronize()` of that device right after it returns without raising (so the context isn't faulted). Any other exception in the warm-up, a fault on that synchronize included, is not a dtype left out: it is `RRS-H1002` for the GPU, as above. It is then *not available* on that GPU: its matmul checks don't run, its `self_test.*` metrics are absent, the worker logs one line naming the GPU and the dtype, and it is not a failed check. The GPU's verdict comes from the other checks, so a GPU that can't run `bfloat16` still passes for `float32` work. An exception in a timed check of a dtype whose warm-up passed is `RRS-H1002`, as above. Only a wrong or unrepeatable result (`RRS-H1001`), a crash or exception in a check that runs (`RRS-H1002`) or a timeout (`RRS-H1003`, or the watchdog) makes a GPU unusable. Where the dtypes a GPU lacks are recorded: nowhere yet. `SelfTestVerdict` holds `gpu_index`, `usable` and `diagnostic`, and `HardwareProfile` has no per-GPU dtype field; no existing code fits a check left out (`RRS-H1002` makes the GPU unusable, `RRS-H1004` is the capture warning). So the verdict's `diagnostic` stays unset and the record is an open item for M3, which first picks a dtype for a GPU job (14 row 31).
  - *Budget.* `SELF_TEST_BUDGET_SECONDS` (20) is shared equally, as flow 1.6 requires ("an equal share of the 20 s budget"): each GPU's share is 20 / the number of GPUs in the first launch's list. A GPU's time is its device time, measured with CUDA (or HIP) events around the timed checks' device work; the warm-up and the CPU-side comparisons are not counted. With 8 GPUs the share is 2.5 s; the timed work (18 matmuls of at most 4096 × 4096, two tiny forwards) is about 1 TFLOP, well under a second on any GPU Rastai supports. The worker reads the time between checks: a GPU whose time passes its share stops after the check in progress and gets `RRS-H1003`, `{budget_seconds}` its share rounded to one decimal.
  - *One verdict per GPU, by precedence.* When more than one check fails on a GPU, the code highest in this list decides, whatever order the checks ran in: `RRS-H1002`, `RRS-H1003`, `RRS-H1001`, `RRS-H1004` (the order of flow 1.6's chart). So a GPU that computed wrong math and also ran over its share is told `RRS-H1003`. `usable` is false for the three errors and true for a clean pass (no `diagnostic`) or `RRS-H1004`.
  - These numbers come from platform flow 1.6. Spike 05 measured environment installs, not numerics, and set no tolerance; what it showed is the failure the self-test is for, a forced gfx1036 iGPU whose matmuls were up to 100% wrong and different from run to run, which the relative error and the repeat check both catch. The nightly `tests/gpu/` run on the 5080 and the 3090 is what proves the tolerances pass on good hardware (plan M2-20).
- **A CPU-only node** (`cpu` pick, empty `gpu_indices` in the first launch). The worker writes `hardware.self_test_started` with an empty list, runs the float32 forward on the CPU once as a smoke check of the environment (an exception there is `RRS-J1005`, exit 1), writes no verdict, and ends `completed`. The profile then has `self_test_unix_ms` set and only the node's `RRS-H4004` verdicts (below), if the machine has GPUs the pick can't use.
- **The node's watchdog.** The node follows the run's log while the job runs. It kills a launch's process group when the launch hasn't written its first `hardware.gpu_self_test_begun` (with an empty list: hasn't exited) within `SELF_TEST_START_TIMEOUT_SECONDS` (120) of its spawn, when a GPU's verdict isn't followed by the next GPU's `hardware.gpu_self_test_begun` (or the launch's exit) within the same 120 s, or when a GPU's `hardware.gpu_self_test_begun` isn't followed by that GPU's `hardware.gpu_self_tested` within `SELF_TEST_GPU_TIMEOUT_SECONDS` (60): a kernel or the driver hung. The first clock covers torch's start and its device enumeration, which come before the first begun record. The node reads the records as they are written; a begun record or a verdict for a GPU the launch wasn't given (not in its `gpu_indices`), a second verdict for a GPU and a record that doesn't decode are ignored with a warning in `node.jsonl`. The GPU in progress is the GPU of the last `hardware.gpu_self_test_begun` without a verdict; there is none between two GPUs.
- **The node's verdicts.** When a launch ends:
  - killed by the watchdog with a GPU in progress: that GPU gets `RRS-H1003` with `{budget_seconds}` 60;
  - crashed or exited non-zero with a GPU in progress (a segfault in a driver): that GPU gets `RRS-H1002` with `{kernel}` `its checks: the worker process died`;
  - with no GPU in progress (a crash or kill at start or between two GPUs): no GPU is blamed.
  The node applies these verdicts and the launch's own at once (next bullet) before it starts the next launch, so a node killed mid-job loses none of them. It then sends one `job.progress` on `WatchLive` (`fraction` the share of listed GPUs with a verdict, `message` one fixed sentence: `GPU 1 timed out (RRS-H1003); starting the next launch for GPUs 2, 3`, `GPU 1 crashed the worker (RRS-H1002); …`, or `the self-test stopped with no GPU in progress; …`), and none when the job ends instead.
- **Applying the verdicts, and the job's final state.** The node applies a run's verdicts to its live profile, then writes `hardware_profile.json` (below), and only then records the job's final state, in `job.json` and on the wire (`Heartbeat`, `ListJobs`). So a client that sees the job end and then reads `system.hardware` sees the new verdicts. Applying merges per GPU: a GPU with a verdict from this run takes it; a GPU without one keeps its previous verdict; `self_test_unix_ms` becomes the time of the apply and the file's `self_test` section names this job. A job that ended before its first started record changes nothing. A cancelled job applies what it has, like any other end.
- **The job's final state.** `succeeded` when the run reached `completed` (every listed GPU has a verdict, whoever made it). `failed` when a launch made no progress (above): `RRS-J1003` for a launch the watchdog killed before its first begun record, `{reason}` `the self-test made no progress in 120 s` (a hang in torch's start or its device enumeration, which blames no GPU), else the launch's own diagnostic (9.1); GPUs left without a verdict keep their previous one, so a GPU never tested stays out (`RRS-H1005` `not_tested`). `rastai doctor` then prints the job's end with that code and message, and each GPU's verdict or `not tested` from `system.hardware`. `cancelled` on `CANCEL`, `KILL` or `TERMINATE` (reason `preempted`, exit 75, as for every kind); the worker records its run `cancelled` on any of them it lives through, never `preempted`, because a self-test is never resumed (9.5). `STOP`, `PAUSE`, `RESUME`, `CHECKPOINT_NOW` and `STEP` are not delivered to this kind (`RRS-J0004`). A cancel and the watchdog meet under the node's job lock: whichever the node takes first decides. A cancel taken first ends the job `cancelled` and the watchdog's kill is then the cancel's own `KILL`; a watchdog kill taken first gives its verdict, and a cancel that arrives before the next launch ends the job `cancelled` without it.
- **A node killed mid-job.** At start the node finds the job's `job.json` without a final state. If the process still runs, the job is reattached as any job (9.1) and the watchdog restarts its clocks from the reattach. If it is gone, the node applies the verdicts the run's log holds (the GPU in progress gets none: the node can't tell a hang from its own death), then finalizes the job `failed` with `RRS-J3002` as 9.1 says. That is the same order as above, so no comparison of times is needed: a `job.json` with a final state was applied before the state was written, and one without is applied at the start that finalizes it. Verdicts are applied only when the run's started record names the environment id and lock hash of the node's current pick (otherwise they are stale, below). The GPUs left without a verdict are tested by the next `system.doctor`, or by the automatic run within the bound below.
- **How the daemon follows it** (M2-19's rules). `doctor_selftest` is an ordinary node kind with a `runs` row, not a `daemon_task`: the scheduler's queue launches it (after the node's `ListJobs` snapshot, and under the `RRS-H2006` hold above), `reconcile_node` compares its row with the node's `ListJobs`, and `mark_running_jobs_lost` marks it `lost` when the node's link drops, as for `train`; a reconnect that finds it running moves it back as for any job (9.1). It is never resubmitted: the resubmission pass looks only at runs with a `download` row, so a self-test that ends `failed` (`RRS-J3002` included) stays so, and the automatic run's bound (below) decides whether another starts. Between two launches the node lists the job in `ListJobs` and heartbeats as `running`, with `pid` and `process_group_id` 0 and `exit_code` unset (a launch's exit code isn't the job's; it is set once, at the job's end). The daemon's reconcile reads the state, never the pid, so a `running` job with no process is an ordinary running job to it; a node-native `download` is already one. The gap is short (the apply, then a spawn) and bounded by the watchdog's start clock.
- **Walk-throughs.** (a) GPU 0 hangs, GPU 1 is healthy: launch 1 begins GPU 0; after 60 s the watchdog kills it, GPU 0 gets `RRS-H1003` and is applied; launch 2 tests GPU 1, which passes, and writes `completed`; the job succeeds with both verdicts, within 120 + 60 + 120 + 60 s at the worst. (b) GPU 0 crashes the process: GPU 0 gets `RRS-H1002`, launch 2 tests GPU 1, same end. (c) Every GPU hangs, n GPUs: n launches each killed at 60 s after its GPU began, then one empty launch; every GPU gets `RRS-H1003` and the job succeeds within (n + 1) × `SELF_TEST_START_TIMEOUT_SECONDS` + n × `SELF_TEST_GPU_TIMEOUT_SECONDS`, 8 min for two GPUs and 26 min for eight at the worst (a launch's start measured about 2 to 10 s on a CPU, so about 2.5 min and 10 min in practice). (d) The node is killed mid-way: the verdicts already applied stay; the GPU in progress and the ones after it keep their previous verdicts or none; the restarted node finalizes the job `failed` (`RRS-J3002`), and the next `system.doctor` (or the automatic run, within its bound below) tests the GPUs without a verdict. (e) torch hangs while it enumerates the devices: no begun record within 120 s, the watchdog kills the launch, no GPU is blamed, and the job ends `failed` with `RRS-J1003` after 120 s.
- **How the result is used (the fallback).** The verdicts never change the environment pick or `HardwareProfile.backend`: a CUDA or ROCm build of torch computes on the CPU as well, so a node whose GPUs all failed keeps its environment and runs every job on the CPU. The node also gives each detected GPU its pick can't use a verdict of its own, `usable` false with the pick's `RRS-H4004` diagnostic, so every detected GPU has a verdict or is untested. A GPU is usable for jobs only when the node's current profile holds a verdict for it with `usable` true. The node refuses at `StartJob` any job other than `doctor_selftest` whose `gpu_indices` names another GPU, `queued → failed` with `RRS-H1005`, `{reason}` one fixed word: `failed` (a self-test verdict that isn't usable), `unsupported` (the pick's `RRS-H4004` verdict) or `not_tested` (no verdict). The daemon never puts such a GPU into `gpu_indices`; it reads the verdicts from the node's `HardwareProfile`. A job with empty `gpu_indices` runs on the CPU. In M2 no job is given a GPU (training is CPU-only, `cpu_training_plan`), so the rule first matters in M3; what M3 does with a GPU job sent while a self-test is pending is left to M3 (the change entry). The fallback is recorded in the profile itself, one verdict per GPU with its diagnostic, which `system.hardware` shows; the node also logs each unusable GPU with its code in `node.jsonl`, and `RRS-H0001` when no GPU is usable.
- **Across restarts.** Staleness is checked at node start only. The node reads `hardware_profile.json` at start and keeps its self-test verdicts while they are current: the GPUs (each GPU's `index`, `name`, `architecture`, `vram_bytes` and `vendor`), `driver_version` and `backend` equal the new detection's, and the picked environment's id and lock hash equal the `self_test` section's (the id only for a named environment folder, which has no lock). Otherwise the verdicts are stale: the live profile starts with `self_test_unix_ms` 0 and only the pick's `RRS-H4004` verdicts, so every other GPU is untested until the next self-test. So a failed GPU stays out across restarts, and only a new self-test (a new `system.doctor`) or a change of hardware, driver or environment clears it; the second leaves it untested, which the automatic run then tests. The pick compared is the folder M2-19's rule chooses for the backend's id (4.4, "`EnsureEnvironment` from the daemon"): the uv folder of the bundle's current lock, compared by id and lock hash; else a developer-named folder, compared by id with an empty lock hash; so a move between the two (an install that makes the uv folder ready beside `cpu-dev`) changes the lock hash and makes the verdicts stale at the next start. What this misses: an environment folder changed while the node runs (such an install included: the verdicts stay until the next node start), and a named development folder changed in place (compared by id only). A partial detection (`RRS-H0002`) can empty `driver_version`, which makes the verdicts stale and re-runs the self-test at each such start.
- **The automatic run.** Platform flow 1.2 has the node run the self-test on its own; the daemon starts it instead, because only the daemon makes jobs and runs (it is the index's one writer, 8.2, and the scheduler sends every `StartJob`). Once per connection, once the node is ready for launches (its post-connect `ListJobs` snapshot is recorded, "Launches wait for the node's job list" above), the daemon submits a `doctor_selftest` job when the node's profile lists a detected GPU without a verdict and the node has no live `doctor_selftest` job. It isn't journaled and has no command id: the job and its run are the record. A CPU-only node is never tested automatically, and neither is a node whose GPUs all have verdicts (14 row 30). The bound: after an automatic run for a node ends `failed` or `cancelled`, whatever the code, the daemon submits no further automatic run for that node until the daemon restarts (it keeps the node ids in memory); `system.doctor` is always allowed. So a GPU or a driver that hangs costs at most one automatic run per daemon start, not one per connection. On a fresh install the environment isn't ready yet, so the automatic run waits `queued` under the `RRS-H2006` hold and runs once the First Run's `system.env.install` has made it ready; the First Run's own `system.doctor` then answers with that live job rather than starting a second one (6.7).
- **`hardware_profile.json`** (`<data>/node/`, 8.1; keys in 15.8). `{"format_version": 1, "hardware": <HardwareProfile>, "self_test": {"job_id", "run_id", "environment_id", "environment_lock_hash", "gpu_indices": [...], "fingerprint": <HardwareFingerprint>}}`, the two messages in the protobuf JSON mapping (4). `hardware` is the profile as detected at the node's start with the self-test fields set; `self_test` is the last applied job's, `fingerprint` from its started record. Only the node writes it, when it applies verdicts (above): to `hardware_profile.json.tmp` created new with mode 0600 (a leftover one is removed first), written, fsynced, renamed over the file, then the folder fsynced. It is read once, at node start, through `read_json` with a cap of `HARDWARE_PROFILE_MAX_BYTES` (1 MiB); a file that is missing, too large, not this shape or of another `format_version` is ignored and counts as no self-test. An ignored file that exists is logged in `node.jsonl` with `RRS-S0006` at that code's own severity (error); the node still starts. It has no age limit: a profile is valid until stale (above). It is a cache of what the node returns, never a second source: `GetHardware`, `Handshake` and so `system.hardware` (6.6) return the node's live profile, which holds the verdicts read from the file or applied since. `system.bundle` copies it (6.7).

**`InterventionSet` is not a proto message.** It is a `rastai-formats` type (section 5.2), because users write it, steering presets store it and plugin `types.json` files refer to it (`core:InterventionSet`). It crosses the wire as `interventions_json` and is validated at both ends like any `_json` payload. `GenerateRequest` carries it as well as `SetInterventions`. A worker that has lost the session (evicted or restarted) therefore still applies the right interventions, just as the full `prompt_token_ids` let it rebuild the KV cache.

**`JobSignal`**: one meaning per value. The worker acts on Control values at the next step boundary.

| Signal | Node sends | Worker does | Exit | Job ends | Run ends | Used by |
|---|---|---|---|---|---|---|
| `CANCEL` | `WorkerService.Control(CANCEL)`; if the RPC fails, SIGINT to the group (sets the same flag) | stops at the next step boundary, writes no checkpoint | 3 | `cancelled` | `cancelled` | `job.cancel` |
| `STOP` | `WorkerService.Control(STOP)` | writes a final checkpoint (kinds with nothing to save skip it), records the run `completed` with reason `stopped` | 0 | `succeeded` | `completed`, reason `stopped` | `train.stop`; cancelling a Teach it, RLHF or sweep chain (sent to its running child) |
| `CHECKPOINT_NOW` | `WorkerService.Control` | checkpoints, keeps running | none | `running` | `running` | `train.checkpoint` |
| `PAUSE`, `RESUME`, `STEP` | `WorkerService.Control` | pauses; resumes; runs one step, then pauses | none | `paused`; `running`; `paused` | unchanged | step mode |
| `TERMINATE` | SIGTERM to the process group | preemption: writes a checkpoint if it fits the preemption budget (kinds with nothing to save skip it), emits `train.preempted`, exits | 75 (every kind, even with nothing to save) | `cancelled`, reason `preempted` | `preempted` (resumable) | the version-independent stop, e.g. a worker the node can't speak to after an update. The OS sends the same SIGTERM on shutdown or a spot notice. |
| `KILL` | SIGKILL to the process group at once | nothing; it writes no final records | killed by signal | `cancelled` | `cancelled`, no checkpoint (the daemon writes it, because the worker can't) | the node's last resort, for a job still alive after `STOP_GRACE_SECONDS` (120) |

- `STOP` is a Control value, not a signal, because SIGTERM must keep meaning preemption in every version (any version can stop any older worker with it).
- A `CANCEL`, `STOP` or `TERMINATE` that hasn't ended the job by the node's grace period is followed by `KILL` (`RRS-J1003`).
- Exit codes and job states are also listed in section 9.1.

**The M1 skeleton** (M1-10). Files `node_service.proto`, `jobs.proto`, `live.proto` and `node_hub_service.proto` hold only the RPCs and messages below; every other RPC and message of this section arrives with the milestone that uses it, in its own contract PR (node layout 3.6). Golden messages: `fixtures/proto-golden/node/`. A refusal comes back as a `Diagnostic` in the response with gRPC status `OK` (section 4). An RPC with no arguments yet takes its own empty request, so fields can be added without a breaking change.

| Message | File | Fields |
|---|---|---|
| `JobKind` | `jobs.proto` | `JOB_KIND_SERVE_INSPECTABLE` = 1, `TRAIN`, `EVAL`, `GYM`, `LENS`, `DATA_IMPORT`, `DATA_CHECK`, `COMPILE`, `EXPORT`, `DOCTOR_SELFTEST`, `PLUGIN_MODULE`, `DOWNLOAD`, `TRANSFER`, `SERVE_FAST`, `DAEMON_TASK` = 15, in the order of 9.1 |
| `JobSignal` | `jobs.proto` | `JOB_SIGNAL_CANCEL` = 1, `STOP`, `PAUSE`, `RESUME`, `CHECKPOINT_NOW`, `STEP`, `TERMINATE`, `KILL` = 8 |
| `JobSpec` | `jobs.proto` | `job_id`, `run_id`, `JobKind kind`, `environment_id`, `entry`, `arguments_json`, `ResourceRequest resources`, `repeated string network_hosts`, `data_policy`, `checkpoint_policy_json`, `plugin_id` |
| `JobInfo` | `jobs.proto` | `job_id`, `run_id`, `JobKind kind`, `JobState state`, `uint32 pid`, `uint32 process_group_id`, `started_unix_ms`, `optional int32 exit_code` (set only once the process exited, since 0 is a real code), `Diagnostic last_error`, `rastai.events.v1.DownloadFinished download_finished` = 10 (M2-17: set on a `download` job once it has ended) |
| `SignalJobRequest` / `SignalJobResponse` | `jobs.proto` | `job_id`, `JobSignal signal` (`sandbox_id` and `arguments_json` join with step mode, M7) / `Diagnostic diagnostic`: unset when the node delivered the signal, else `RRS-J0004` with the reason (no such job, the job has ended, no signal named, a `Control` value before the worker registered, or the delivery failed), or the worker's own `ControlResponse.diagnostic` |
| `ListJobsRequest` / `ListJobsResponse` | `jobs.proto` | no fields yet / `repeated JobInfo jobs` |
| `WatchRunEventsRequest` | `jobs.proto` | `run_id`, `uint64 after_sequence`; the stream is `rastai.events.v1.EventRecord` |
| `WatchLiveRequest` | `live.proto` | no fields yet |
| `LiveEvent` | `live.proto` | `job_id`, `session_id`, `emitted_unix_ms`, then `oneof payload { JobProgress job_progress; JobLogLine job_log_line }` (the `events.v1` messages). The later payloads of 4.9 join the oneof with the next free numbers, so it stays last |
| `HandshakeRequest` | `node_service.proto` | `uint32 protocol_version`, `repeated string capabilities`, `app_version`, `daemon_id`, `bytes daemon_nonce`, `sent_unix_ms`, `bytes daemon_signature`, `hub_socket_path` (`tokenization_overrides` joins in M3) |
| `HandshakeResponse` | `node_service.proto` | `node_id`, `uint32 protocol_version` and `app_version` (the node's own, for the decision in designer flow C3b), `repeated string capabilities`, `HardwareProfile hardware`, `session_token`, `bytes node_signature`, `Diagnostic diagnostic` |
| `GetHardwareRequest` / `GetHardwareResponse` | `node_service.proto` | no fields yet / `HardwareProfile hardware`, `NodeTelemetry telemetry`, `repeated EnvironmentInfo environments` = 3 (M2-19) |
| `HeartbeatRequest` / `HeartbeatResponse` | `node_hub_service.proto` | `node_id`, `NodeTelemetry telemetry`, `repeated JobInfo jobs` (leases, models, sandboxes and `tokenization_overrides_hash` join in M3 and M5) / no fields yet (`tokenization_overrides` joins in M3) |

`NodeHubService.ExecuteCommand` takes `rastai.commands.v1.ExecuteRequest` and returns `ExecuteResponse`, so a command looks the same from a node as from any other client.

**The session token in metadata** (M1-47). The token a `HandshakeResponse` hands out travels in the gRPC metadata key `rastai-session-token`, as text, on every later call of that session: the daemon sends it on each `NodeService` call after `Handshake`, and the node on each `NodeHubService` call. The daemon's `NodeHubService` refuses a call without the token of its current session with that node with `RRS-N0009` (gRPC status `UNAUTHENTICATED`, because the call never ran). The node's own check of the token on `NodeService` calls is open risk R6 of the threat model and lands before any remote node exists (M9-E02); until then every caller of `node.sock` has passed the same-user check. `Handshake` itself never carries the key. In M1 `ExecuteCommand` answers `ok: false` with `RRS-P1004`: a call names its plugin only once plugin modules exist (M4), and the daemon runs no command without a principal.

### 4.5 `rastai.worker.v1`

**`WorkerService`**, served by each Python job on `jobs/<job_id>.sock`; the node is the client.

| RPC | Direction | Purpose |
|---|---|---|
| `Hello` | unary | `WorkerInfo{job_id, pid, kind, protocol_version, rastai_version, environment_id}`; used on start and, after `Register`, on reattach |
| `Control` | unary | `ControlRequest{action, sandbox_id, arguments_json}`: CANCEL, STOP, PAUSE, RESUME, CHECKPOINT_NOW, STEP (meanings in the `JobSignal` table, 4.4) |
| `Generate` | server stream | serve jobs: same `GenerateRequest` / `GenerateEvent` as the node |
| `ForkSession` / `CloseSession` | unary | branch / free a session's KV cache |
| `SetInterventions` | unary | apply `interventions_json` (an `InterventionSet`) to a session; the worker parses it with `rastai_formats` |
| `FetchTensor` | server stream | raw `TensorChunk`s for zoom |
| `WatchLive` | server stream | `LiveEvent`s (progress, peek, log lines) |
| `HandleCommand` | unary | plugin modules: `CommandCall{command_id, arguments_json, principal}` → `CommandReply{result_json, Diagnostic[], document_edits[] (DocumentEdit), follow_up_jobs[]}` |

**`WorkerHostService`**, served by the node on `worker-host.sock`; jobs are clients.

| RPC | Direction | Purpose |
|---|---|---|
| `Register` | unary | job announces its socket; node checks the token (first, also on reattach) |
| `ResizeLease` | unary | ask for more or less VRAM |
| `GatewayGenerate` | server stream | node-local gateway (rollouts, judges on local models); a local model that isn't loaded is loaded first under an evictable lease, as `model.load` does. The node returns the log record in `GenerateFinished.gateway_log`; the job appends `gateway.request_logged` (7.3). |
| `TokenizeChat` | unary | `TokenizeChatRequest{model_ref, conversations_json[], add_generation_prompt, render_only}` → `TokenizeChatResponse{results[]{token_ids[], target_mask (bytes, 1 = target)}, Diagnostic[]}`; training and benchmark templates go through the gateway's tokenizer. Loads the model's tokenizer like `GatewayGenerate`. |
| `CreateSandbox` / `ExecInSandbox` / `RemoveSandbox` / `PauseSandbox` / `ResumeSandbox` | as SandboxService | proxied with the job's sandbox cap; a rollout pauses its own sandbox |
| `ListTools` / `CallTool` | unary | `ListToolsRequest{sandbox_id}` → `tools[]{name, description, input_schema_json}`; `CallToolRequest{sandbox_id, tool_name, arguments_json}` → `{result_json, is_error, Diagnostic}`: gym tools through the node's `rastai-mcp` client |
| `PutBlob` / `GetBlob` | client / server stream | blob store access in `BlobChunk`s (`GetBlobRequest`) |
| `ExecuteCommand` | unary | forwarded to `NodeHubService.ExecuteCommand` |

A plugin module starts jobs only through `CommandReply.follow_up_jobs`; the daemon starts them as the plugin principal, so scheduling and the journal stay in the daemon. There is no `WorkerHostService.StartJob` in the prototype (plan §10 row 31).

**The M1 skeleton** (M1-10, worker protocol v0). Files `worker_service.proto` (`Hello`, `Control`, `WatchLive`) and `worker_host_service.proto` (`Register`); every other RPC above arrives with the milestone that uses it (node layout 3.6). Golden messages: `fixtures/proto-golden/worker/`. The job token is never a field: it travels in gRPC metadata (3.2) under the key `rastai-job-token`, as the 64 lowercase hex characters of `RASTAI_JOB_TOKEN`. The worker sends it on every `WorkerHostService` call and the node on every `WorkerService` call; each side refuses a call without it or with another job's token. `job.json` `job_token_hash` is `rastai_formats::hashing::hash_bytes` of those 64 characters (`blake3:<64 hex>`, 8.6).

| Message | File | Fields |
|---|---|---|
| `HelloRequest` / `WorkerInfo` | `worker_service.proto` | no fields yet / `job_id`, `uint32 pid`, `rastai.node.v1.JobKind kind`, `uint32 protocol_version` (`WORKER_PROTOCOL_VERSION`), `rastai_version`, `environment_id` |
| `ControlRequest` / `ControlResponse` | `worker_service.proto` | `rastai.node.v1.JobSignal action` (only the six Control values; `TERMINATE` and `KILL` are OS signals; `sandbox_id` and `arguments_json` join with step mode, M7) / `Diagnostic diagnostic` |
| `RegisterRequest` / `RegisterResponse` | `worker_host_service.proto` | `job_id`, `job_socket_path` / `Diagnostic diagnostic` (a wrong token is `RRS-J2002`) |

`WorkerService.WatchLive` takes `rastai.node.v1.WatchLiveRequest` and streams `rastai.node.v1.LiveEvent`, the same messages as `NodeService.WatchLive`, so the node passes a worker's events on unchanged.

### 4.6 `rastai.provider.v1` (Phase 3)

`ProviderService`, served by a provider process: `Offers` (unary: GPU types, prices, regions), `Provision` (server stream: progress until the machine is up and `rastai node` is started), `Status`, `Stop`, `Terminate`, `ListBillable` (all unary). Messages: `Offer`, `ProvisionRequest`, `MachineInfo`, `BillableResource`.

### 4.7 Non-protobuf wire formats

| Boundary | Format | Owner |
|---|---|---|
| OpenAI / Anthropic endpoints | their published HTTP JSON + SSE | `rastai-gateway` |
| MCP | JSON-RPC 2.0 | `rastai-mcp` |
| llama-server | its HTTP API, pinned build | `rastai-node/src/fast_runtime.rs` |
| Docker Engine API | HTTP JSON, pinned API version | `rastai-sandbox` |
| Plugin iframe bridge | JSON-RPC 2.0 over postMessage | `@rastai/plugin` (bridge) |
| Archive database | MySQL protocol, SQL built in one function (`build_upsert`) | `rastai-archive` |
| Archive blob target | files in the `ab/<hash>` layout; later S3 HTTP with SigV4 | `rastai-archive` |
| MCP `tools/call` retry key | JSON-RPC 2.0 `params._meta.idempotencyKey`, a string (MCP keeps `_meta` for protocol metadata and allows custom keys in it; the name is unprefixed as #268 names it, and a later MCP key that collides is settled by a new contract entry, not a silent rename). A present value that isn't a string is refused with `RRS-C0002`, before the command runs. Missing or empty means no key. The value is passed to `Execute` as `ExecuteRequest.idempotency_key` (4.2), so a retry with the same key and command replays the first response (flows/platform.md 3.1) | `rastai-mcp` (`/mcp`) |
| `DesktopLaunchInfo` | one JSON line on stdout: `{url, cli_version, daemon_version, runtime_dir, config_dir, updates: {channel, auto_check}}`, `url` = `http://127.0.0.1:<port>/#login=<code>` | `rastai-cli` |

### 4.8 Plugin iframe bridge methods

MCP Apps method names are used where MCP Apps defines one. Rastai additions use the `rastai/` prefix.

| Method | Direction | Purpose |
|---|---|---|
| `ui/initialize` | iframe → host | handshake; host returns the resolved theme tokens (5.6), mode (Basic/Advanced), locale, granted permissions |
| `tools/list` | iframe → host | commands this plugin may call |
| `tools/call` | iframe → host | execute a command (maps to `Execute` with `acting_plugin_id`); the result carries `_meta["rastai/outcome"] = {job_id, diagnostics, journal_id}` |
| `resources/read` | iframe → host | read a `ui://` resource of this plugin |
| `rastai/subscribe` / `rastai/unsubscribe` | iframe → host | event types to receive |
| `rastai/event` | host → iframe | params `{ "events": BusEvent[] }` (as JSON), batched per animation frame, at most 256 per message |
| `rastai/theme_changed` | host → iframe | new resolved theme tokens or mode |
| `ui/open-link` | iframe → host | open a URL after host confirmation |

### 4.9 Wire messages named by the layout docs

The fields of the messages below are fixed here; the node layout §3.2 explains why each exists.

| Message | Package | Fields |
|---|---|---|
| `TokenizationOverride` | `node/v1` | `model_hash`; `template_source` (`user` or `plugin:<plugin_id>/<template_id>`), `template_text`, `template_hash`; `tokenizer_source` (`plugin:<plugin_id>/<tokenizer_id>`), `tokenizer_folder` (under `<cache>/tokenizers/`). Empty means "the model's own files". |
| `EnvironmentInfo` | `node/v1` | `environment_id`, `lock_hash`, `path`, `python_version`, `torch_version`, `size_bytes`, `ready`, `expected_download_bytes` (M2-19: the bytes a sync is expected to download, the figure the node's own disk check uses) |
| `EnsureEnvironmentRequest` | `node/v1` | `environment_id`, `lock_hash`, `plugin_id`, `plugin_version` (the request of `EnsureEnvironment`) |
| `EnvironmentProgress` | `node/v1` | `environment_id`, `state` (one of `resolving`, `downloading`, `installing`, `verifying` (the phases of node layout 7.6), then `ready`), `fraction` (0 to 1, when known), `message`, `Diagnostic diagnostic` (set when the step failed, e.g. RRS-H2004 or RRS-S3001) |
| `EnsureEnvironmentEvent` | `node/v1` | oneof `EnvironmentProgress progress`, `EnvironmentInfo info`: one item of the `EnsureEnvironment` stream, the info last |
| `GatewayLogEntry` | `node/v1` | the `gateway_log` row of 8.3 with `prompt_ids` and `generated_ids` as `repeated uint32`, plus `run_id`, `finish_reason`, `stop_kind`, and for a chat turn `conversation_id`, `message_id`, the assistant `parts_json` |
| `GatewayGenerateRequest` | `node/v1` (also `WorkerHostService`) | `model_ref` or `served_model_name`, `messages_json` or `prompt_token_ids`, `prior_token_ids`, `SamplingSettings`, `max_new_tokens`, `stop_token_ids`, `return_logprobs`, `LensRequest lens`, `pin_attention_kernel`, `session_id`, `run_id`, `purpose` (`rollout`, `judge`, `command`, `replay`) |
| `LiveEvent` | `node/v1` | `job_id`, `session_id`, `emitted_unix_ms`, oneof `JobProgress`, `JobLogLine`, `LivePacket`, `GymPeekStep`, `TransferProgress`, `DownloadProgress`, `EgressActive` |
| `SandboxCaps` | `node/v1` | `cpu_count`, `ram_bytes`, `time_seconds`, `pids_limit`, `disk_bytes` |
| `ExecFrame` | `node/v1` | oneof `start{command[], environment[], working_directory}`, `stdin`, `stdout`, `stderr`, `exit{exit_code, timed_out}` |
| `TensorChunk` | `node/v1` | `point`, `shape[]`, `dtype`, `offset_bytes`, `bytes`, `last` |
| `TokenAlternative` | `node/v1` | `token_id`, `logprob` |
| `WatchRunEventsRequest`, `SandboxIdRequest`, `HandleCommandRequest`, `WatchLiveRequest`, `SetInterventionsRequest`, `SignalJobRequest`, `ControlRequest`, `RequestLeaseRequest` | `node/v1`, `worker/v1` | per-RPC requests as in 4.4–4.5 |
| `BlobChunk`, `GetBlobRequest` | `worker/v1` | `hash` (first chunk), `offset_bytes`, `bytes`, `last` |
| `DocumentEdit` | `worker/v1` | `document_id`, `forward_patch_json` (an edit a plugin command asks the daemon to apply and journal) |
| `GatewayRequestLogged` | `events/v1` | `request_id`, `run_id`, `model_ref`, `model_hash`, `runtime`, `finish_reason`, `prompt_token_count`, `generated_token_count`, `started_unix_ms`, `finished_unix_ms`, `prompt_ids_hash`, `generated_ids_hash`, `record` (`BlobRef` of the proto-encoded `GatewayLogEntry`). No conversation content in run logs: the daemon writes the `gateway_log` row from the record blob, then deletes the blob. |
| `EgressActive` | `events/v1` | `purpose`, `host`, `subject_id` |
| `DownloadProgress` | `events/v1` | `model_ref`, `bytes_done`, `bytes_total` (the payload of the ephemeral `download.progress`; also a `LiveEvent` payload) |
| `DownloadFinished` | `events/v1` | `model_ref`, `revision`, `ok`, `model_hash`, `size_bytes`, `Diagnostic diagnostic` (the reason when `ok` is false, e.g. RRS-N3009; a note on a success, e.g. RRS-N3010, or unset), `license`, `gated` (M2-19: from the Hub answer that fixed the commit; 4.4), `fetched_every_file` (M2-19: this job fetched every file from its first byte, none already in the cache and none resumed; 8.2) |
| `GpuSelfTestBegun` | `events/v1` | `uint32 gpu_index` (the physical index of the GPU whose checks start now). The payload of `hardware.gpu_self_test_begun`, `EventPayload` field 22 (M2-20, 4.4) |
| `SelfTestStarted` | `events/v1` | `repeated uint32 gpu_indices` (the physical indexes the self-test will test, ascending; empty on a CPU-only node), `rastai.common.v1.HardwareFingerprint fingerprint` (4.1). The payload of `hardware.self_test_started`, `EventPayload` field 20; `hardware.gpu_self_tested` is field 21 and carries a `rastai.common.v1.SelfTestVerdict` as it is (M2-20, 4.4) |
| `GetSecretRequest`, `GetSecretResponse` | `node/v1` | request `purpose` (15.7), `job_id`; response `value`, `expires_unix_ms`, `Diagnostic`. The daemon answers only for a purpose the job allows, and the rule comes from the job's kind (`JobSpec.kind`), because `JobSpec` has no purposes field. In M2, `hf_download` goes only to a job of kind `download` that is live (not ended), starting or running, on the node that calls (a node-native download asks at once, before the daemon's index has seen it running). An unknown purpose, a purpose the job's kind doesn't allow, or a job the daemon doesn't know, that has ended or that runs on another node gets no `value` and the `Diagnostic` `RRS-S4007`, whose `{reason}` is one fixed word: `unknown_purpose`, `purpose_not_allowed`, `unknown_job`, `job_not_running` or `other_node`. A purpose the job may use but whose secret isn't saved answers an empty `value` and no `Diagnostic`: GetSecret is an optional lookup (8.5), so the node goes on without a token, and a gated file then fails with `RRS-N3005`. When `secrets.enc` or `secrets.key` is refused (`RRS-S4005`) or unreadable (`RRS-S4006`), the answer is an empty `value` with that code as its `Diagnostic`, and the node goes on the same way and keeps the code as a note on `download.finished`. A `download` job that gets `RRS-S4007` goes on the same way, without a token, and keeps that code as its note (4.4). Other kinds and purposes that later flows expect (a remote job's node asking for `hf_download` after `StartJob` and fetching HF weights and datasets, flows/designer-gym-remote.md C5; a gated HF dataset, flows/training-evaluation.md 2.4; `harness:<name>` at sandbox creation, flows/designer-gym-remote.md B1, M7; `mysql:<connection_name>` for a `data_import` job with that host in its `network_hosts`, M5-E07) arrive with their own milestones' contract PRs, which extend this rule. |

---

## 5. Documents Owned by `rastai-formats`

### 5.1 Shared rules

- Every definition document is JSON (§15). Zip containers hold a JSON document at a fixed path.
- **Schema id:** `<type>/<schema_version>`, e.g. `rastai.model/1`. `schema_version` is an integer per type, starting at 1.
- **`$schema` URL:** `https://schemas.<domain>/<type>/<schema_version>.json` (domain open; section 14). The same files are generated into `schemas/<type>/<schema_version>.json`.
- **Content hash:** BLAKE3 of the canonical JSON (keys sorted, no insignificant whitespace, UTF-8) with `content_hash` itself removed. Written as `blake3:<64 hex>`.
- **Canonical JSON** (`rastai-formats` `json/canonical.rs`, the only implementation; every content hash depends on it, so a change to these rules changes every hash):
  - no whitespace between tokens;
  - object keys sorted by Unicode code point, which is the byte order of their UTF-8, at every level;
  - strings as UTF-8, escaping only `"`, `\` and the control characters U+0000–U+001F: `\b \t \n \f \r` in short form, the others as `\u00xx` with lowercase hex; nothing else is escaped (`/`, U+007F and U+2028 are written as they are);
  - `null`, `true` and `false` as they are;
  - a number the reader holds as an integer (no fraction and no exponent in the text, not `-0`, and it fits u64 or i64) as plain decimal digits, exactly;
  - any other number as JavaScript's `Number.prototype.toString` writes the f64: the shortest digits that read back to the same f64, plain decimal while the decimal point is within 21 digits of the first digit and down to `0.000001`, exponent form outside that (`1e+21`, `1.5e-7`), and `-0` as `0`. So `1.0`, `1e0` and `10e-1` all become `1`.
  - **Differences from RFC 8785** (the JSON Canonicalization Scheme), deliberate because only this crate computes hashes: keys are sorted by code point, where RFC 8785 sorts by UTF-16 code unit (the orders differ only between keys that hold characters above U+FFFF and keys that hold U+E000–U+FFFF at the same place); and an integer outside ±2^53 is written exactly, where RFC 8785 first rounds every number to an f64. So the integer `1152921504606846976` (2^60) and the float `1152921504606846976.0` have different canonical text (`1152921504606846976` and `1152921504606847000`) and different hashes.
- **Timestamps** inside documents are RFC 3339 UTC strings (`2026-10-10T12:00:00Z`).
- **Migrations:** `schema_version` drives an upgrade chain (`migrate_<type>_v1_to_v2`, ...). Files from a newer version open read-only (§23).
- **Secrets are never fields.** A field that names a secret holds a keychain account name (`password_secret`), never the value.
- **Journal redaction.** Fields marked `secret` or `content` in `describe_<type>()` of a command's arguments or of its result are written to the journal as `"<redacted>"`: in `arguments_json` and in `result_json` alike. `secret` marks a credential passed once (`ArchivePurgeArgs.admin_password`) or shown once (`TokenCreateResult.token`, `TokenLoginCodeCreateResult.code`); `content` marks conversation or user-written text (6.5). In the generated schemas the two flags are `x-rastai-secret` and `x-rastai-content`, written only on the fields that carry them (15.1), so the editors and copy-as read the same marking as the journal. Printing never shows a `secret` field either: the Rust type's Debug is hand-written and prints it as `"<redacted>"` (`SecretSetArgs`, `HfLoginArgs`, `TokenCreateResult`, `TokenLoginCodeCreateResult`), and the generated Python dataclass declares it with `field(repr=False)`. The journal never holds either, so `rastai.db` and the archived `command_journal` carry no credential and no conversation content. An idempotent replay (flows/platform.md 3.1) returns the stored, redacted result: a retried `token.create` makes no second token and answers with the first one's `token_id` and `"<redacted>"` as its text, so a caller that lost the token revokes it and creates another. Because the redacted arguments can't tell two requests apart that differ only in a secret, the idempotency check compares `command_journal.arguments_hash` instead (8.2): the same key with the same command and other arguments, a different secret included, is `RRS-C0004`, never a replay. A row without a hash can't be compared, so its key is refused the same way.

**Shared header (§15)**, on every definition document:

| Field | Type | Meaning |
|---|---|---|
| `$schema` | string | schema URL |
| `type` | string | e.g. `rastai.model` |
| `schema_version` | integer | per type |
| `created_with` | string | `rastai <app version>` |
| `id` | string | stable id (section 8.6), kept across edits |
| `content_hash` | string | BLAKE3 of canonical content |
| `derived_from` | string[] | `<id>@<content_hash>` of parents (remix, import source) |
| `authors` | string[] | free text names |
| `license` | string | SPDX id |
| `source_url` | string | where it came from, if anywhere |
| `requires` | object | `{plugin_id: semver range}` |

### 5.2 Document types

Each type is defined once in `crates/rastai-formats/src/documents/` (the file is named in the last column where other docs refer to it).

| Document | Type / schema id | Container | Main fields (after the header) |
|---|---|---|---|
| **ModelSpec** `.rrsmodel` | `rastai.model/1` | JSON | `graph{nodes[], edges[]{from_node, to_node, to_input}}` (an edge feeds output 0 of `from_node` into input `to_input` of `to_node`, 0 by default; only `concat` has inputs past 0, taken in `to_input` order); `blocks{block_id: graph}` (reusable graphs, M2-01: a block instance stamps one, see the graph node row); `inputs[]` (input map: `name`, `range{start, end}` (positions in the input sequence, end left out, within `defaults.sequence_length`), `encoder_node` (the graph node that takes it as its input 0)); `outputs[]{name, graph_node}` (heads); `objective{kind (`classification`, or `next_token`, the decoder families' language modeling objective, M2-01), settings}`; `defaults{dtype (bf16/fp16/fp32), sequence_length, batch_size}` (the sizes shapes are worked out with); `weights[]{source (hf:/blob:/ckpt:), family, name_mapping, prefix}` (a list, so a design can compose several pretrained parts; plan §10 row 11); `placement{graph_node_id: gpu_index}` (written only by `plan_layer_placement`, 2.4 rule 10). M1-18 built the TextCNN slice; M2-01 adds `blocks`, `objective.kind` `next_token`, and the graph node's `block_ref` and `repeat`, all optional, so a file written before still reads. A block is a graph whose inputs are not all fed inside it: an input of a body node that no body edge feeds takes the input of the block instance (op `block`, its one input at `to_input` 0), so a layer's first norm and its residual add both read the layer's input. The body's output is its one node that no body edge leaves, and the instance stands for that node's outputs, so the shape walk stops at it. The instance's one input is at `to_input` 0 and fed by exactly one edge (`RRS-E2007` for none or two, `RRS-E2006` for a `to_input` past 0), and an input of a body node fed by two body edges is `RRS-E2007`. A body's edges name its own nodes, its ops are in the vocabulary, its node attributes are checked as any node's are (`RRS-E2006`), it holds no block instances (no node of it carries `block_ref` or `repeat`) and no loop without `rnn` (`RRS-E2003`, at the edge that closes it, the search the main graph uses), and its shapes wait until M2-03 builds the decoder blocks (`validate/meaning/model_blocks.rs`) |
| ModelSpec graph node | (part of `rastai.model`) | | `node_id`, `op` (section 5.3), `label`, `attributes{}` (per op, 5.3; checked by layer 3 against the op's description), `train_mode` (`freeze`/`lora`/`train`, `train` by default), `lora{rank, alpha}` (with LoRA training, M5-E03), `block_ref` (instance of a block) and `repeat` (stamp N copies) (both M2-01), `observe` (default true), `opaque{input_shapes, output_shapes, compat_class}` (M6-E04), `layout{x, y, collapsed}` (canvas position and collapse state; plan §10 row 10; M6-E01). Each later field joins `rastai.model/1` as an optional field with the task named |
| **Harness** `.rrsharness` | `rastai.harness/1` (M7) | JSON | `system_prompt`; `tools[]{name, mcp_ref (command/url/server.json ref), enabled, network_hosts[], env_secret_names[]}`; `environment{image, caps{cpu, ram_bytes, time_seconds, pids_limit, disk_bytes}, files[]}`; `reward{kind (metric/reward_function/reward_model), name, settings}`; `tasks[]{task_id, prompt, files[], check}`; `task_sources[]` (Harbor dirs as data) |
| **Dataset** `.rrsdata` | `rastai.data/1` (M5) (`DatasetSpec`, `data.rs`) | JSON | `sources[]{kind, ...}` with kinds `path`, `hf`, `url` (`location`, `revision`, `content_hash`), `blob` (an uploaded file), `inline` (`rows[]` stored in the document), `mysql` (`connection` (`MysqlConnection`, below), `query`, `snapshot_format` `jsonl`/`parquet`); `task` (`classification` (text, or an `image` column), `sft`, `dpo`, `pretraining`, `synthetic_qa`); `converter{kind (declarative/python), ref}`; `columns{}`; `splits{train, validation, test}` (ratios or explicit); `checks{dedupe, leakage, pii}` + last results; `examples[]{example_id, kind (dpo/sft), conversation_id, chosen_message_id, rejected_message_id, target_text}` (references, used only by `dataset.from_conversations`, materialized by `dataset.snapshot`); `snapshot{artifact_id, content_hash, row_count}`; `croissant{}` |
| `.rrsdata` preference row | (an `inline` row) | | `source` (`branch_pick` or `blind_vote`), `prompt{messages[], token_ids[]}`, `chosen{text, token_ids[], model_ref}`, `rejected{text, token_ids[], model_ref}` (absent for SFT), `chosen_side` (`a`/`b`, blind votes only), `edited`, `conversation_id`, `chosen_message_id`, `rejected_message_id` (lineage only). Prefer this branch appends one (default `data/preferences.rrsdata`); a blind A/B vote appends one to `evals/votes.rrsdata`. |
| **Eval suite** `.rrseval` | `rastai.eval/1` (M5) | JSON | `tests[]{test_id, input (messages or conversation ref), expectation{kind (text/keywords/pattern/reference/check_command/held_out_text/none), value}, metric, pass_threshold}`; `pinned_conversations[]`; `judges[]{judge_id, model_ref, rubric, reference_answer, pairwise, calibration{examples[], min_agreement}}`; `benchmarks[]{source, tasks}`; `metrics[]`; `drift{prompt_set_ref, max_kl}`; `pass_rule` (`all` default, `min_fraction`) |
| **Eval result** | `rastai.eval_result/1` (M5) (`EvalResult`, `eval_result.rs`) | JSON blob (artifact kind `eval_result`) | answers, token ids, scores, pass flags, judge transcript hashes, per test and checkpoint |
| **Replay** `.rrsreplay` | `rastai.replay/1` (M4) | Zip | `replay.json` (header, `model_hash`, `model_ref`, `settings`, `branches[]`, `annotations[]`, `hardware_fingerprint` (proto JSON of `HardwareFingerprint`), `fidelity` exact/approximate/proxy); `conversation.jsonl`; `summary/summary.safetensors` + `summary/features.json` (summary layer, always present); `activations/*.safetensors` (optional) |
| **Model diff** | `rastai.model_diff/1` (M4) (`ModelDiffReport`, `model_diff.rs`) | JSON blob | feature-frequency, lens and routing shifts, eval deltas |
| **SAE fit check** | `rastai.sae_fit_check/1` (M4) (`SaeFitCheckReport`) | JSON blob | per-SAE reconstruction quality before and after, stale-label flags |
| **Plugin manifest** (inside `.rrsplugin`) | `rastai.plugin/1` | `rastai-plugin.json` in a Zip | `plugin_id`, `display_name`, `version`, `engines{rastai: semver}`, `requires_capabilities[]` (`designer.node@1`; table 5.5), `contributes{...}` (one list per key of 5.5, all 31; the entries of `commands`, `sections`, `panels`, `settings_pages`, `themes` and `event_handlers` are typed as in the frontend layout 10.1, the others are JSON objects until their extension point is built; rules below), `permissions[]` (names in 6.3), `ui{entry, kind (in_process/iframe)}`, `python{module, lockfile}`, `provider{binaries{platform: path}}`, `dependencies{plugin_id: semver}`, `catalog`, `experimental` |
| Plugin command types | `types.json` beside the manifest | JSON | a list of `TypeDescription` records (5.4) for the plugin's own command arguments and results; `x-rastai-cli-position` hints; core types referred to as `core:<Type>` |
| **Converter** | `rastai.converter/1` (M5) (`ConverterDocument`, `converter.rs`) | JSON in `data/converters/` | column mapping, templates, filters (declarative; the Python fallback is a plugin `Converter`) |
| **Project** `.rrsproj` | `rastai.project/1` | Folder `<name>.rrsproj/` or Zip | `project.json` (header, `name`, `default_node`); folders `designs/ harnesses/ data/ data/converters/ evals/ replays/ presets/ layouts/ runs/` (run records only); `evals/pinned.rrseval` (created on the first pin), `evals/votes.rrsdata` (blind A/B votes), `evals/teach-<run_id>.rrseval` (generated Verify suites); `rastai.lock`; `settings.json` (the project settings layer, 11.1; it holds the project's data policy as `privacy.data_policy`, `local-only`/`trusted-remote`/`any`); `weights/` only in offline bundles |
| **Lock file** | `rastai.lock/1` | JSON `rastai.lock` | `environment{environment_id, lock_hash}`, `plugins{plugin_id: {version, content_hash}}`, `models{model_ref: {revision, model_hash}}`, `datasets{id: content_hash}` |
| **Conversation** | `rastai.conversation/1` (M3) | JSONL | line 1: header (`conversation_id`, `title`, `model_ref`, `model_hash`, `chat_template_hash`, `fidelity`); then one message per line: `message_id`, `parent_id`, `role`, `parts[]{kind (text/image/audio/tool_call/tool_result), ...}`, `token_ids[]` (optional; for assistant rows the full context), `settings` (proto JSON of `SamplingSettings`), `max_new_tokens`, `created_at`, `branch_label`, `starred`, `pinned` |
| **Run record** | `rastai.run_record/1` | JSON `runs/<run_id>/run.json` | `run_id`, `kind` (9.5 list), `job_spec` (proto JSON of `JobSpec`), `recipe{name, settings}`, `dataset_hashes[]`, `base_model{model_ref, model_hash}`, `plugin_versions{}`, `environment_lock_hash`, `seed`, `hardware_fingerprint` (proto JSON of `HardwareFingerprint`), `git_commit`, `app_version`, `parent_run_id`, `chain{steps[]{step_name, child_run_id, command_id, arguments_json, optional}}` (chain runs: each step with the child run id assigned when the chain is created), `source{kind, location, original_run_id}` (imported runs), `created_at` |
| **Resume state** | `rastai.resume/1` | JSON `resume.json` in a checkpoint folder | `run_id`, `step`, `epoch`, `samples_seen`, `dataloader{dataset_hash, split, shuffle_seed, epoch, position}`, `rng_file` (`rng.safetensors`), `weights_file`, `optimizer_file`, `scheduler{}`, `recipe_state{}`, `created_at` |
| **Steering preset** | `rastai.steering_preset/1` (M4) | JSON in `presets/` | `model_hash`, `interventions` (an `InterventionSet`, next row), `served_model_name`, `notes` |
| Intervention set | `InterventionSet` (shared type, no header) | inside other documents and command arguments | `steering[]{point, vector_ref, strength}`, `ablations[]{point, head}`, `feature_edits[]{sae_id, feature_index, strength}`, `expert_overrides[]{layer, expert, action}`. Defined once in `rastai-formats/src/documents/steering_preset.rs`. It crosses the wire as `interventions_json` (4.4), and a plugin's `types.json` names it `core:InterventionSet`. |
| MySQL connection | `MysqlConnection` (shared type, no header; `mysql_connection.rs`) | inside `settings.json` (`archive.connection`) and `.rrsdata` `mysql` sources | `name`, `host`, `port` (3306), `socket_path`, `database`, `user`, `password_secret` (a keychain account, never the password), `tls{mode (required/verify_identity/disabled), ca_file}`. `disabled` validates only for a loopback host or a Unix socket (one TLS policy for the archive and the reader). Golden type-mapping fixtures in `fixtures/mysql/type-mapping/` are checked by both Rust and Python. |
| **Workspace layout** | `rastai.layout/1` (M6) | JSON in `layouts/` | `root` tree: `{kind: split/tabs/panel, direction, sizes[], children[], panel_id, section_id, mode_override, theme_override (M8 or Phase 2)}` |
| **Keybindings** | `rastai.keybindings/1` (M6) | JSON | `bindings[]{keys, command_id, arguments_json, when}`; `when` is empty or one `<key>=<value>` test on a context key (15.6) |
| **Theme** | `rastai.theme/1` (`ThemeDocument`, `theme.rs`) | JSON (`<plugin>/themes/<name>.theme.json`; built-ins in `@rastai/ui`) | `name`, `base` (`light`/`dark`), `colors{role: "#rrggbb"}`, `typography{font_family_ui, font_family_mono, font_weights{regular, medium, bold}, font_sizes_px{xs, sm, md, lg, xl, xxl (optional)}, line_heights{body, heading, code}}`, `density{comfortable{spacing_px[]}, compact{spacing_px[]}}`, `radius_px{small, medium, large}`, `motion{fast_ms, slow_ms, easing}`, `focus_ring{width_px, offset_px}` (its color is the `focus_ring` role), `elevation{level_1, level_2, level_3}`. Every token group and its keys are required, except `font_sizes_px.xxl`, which may be left out (then it is `xl`); each color role is optional and falls back to `base`. Keys and rules in 5.6. |
| **Tutorial** | `rastai.tutorial/1` (Phase 2) | JSON in `templates/tutorials/` | `title`, `summary`, `steps[]{step_id, text, check_command_id, check_arguments_json, expected{path (JSON Pointer into the check result), test (equals/not_empty/at_least/contains), value}, show_me_command_id, show_me_arguments_json}` |
| **Settings** | `rastai.settings/1` | JSON `settings.json` | the keys in section 11 |
| **Command arguments** | `rastai.command.<command_id>/1` | JSON in `ExecuteRequest.arguments_json` | one `<Name>Args` and `<Name>Result` type per core command (e.g. `ModelLoadArgs`) in `rastai-formats/src/commands/`; plugin commands use their `types.json` |

Later (plan, not M1): `rastai.icon_set/1` (M8) for icon-set plugins.

**Plugin manifest `contributes{}` rules.** Each list is one spec §13 extension point (table 5.5).
- **Every id is checked.** `plugin lint` and the plugin host check the ids in every list against what the module and the UI register (`RRS-P0101`–`RRS-P0103`). A contribution that isn't in the manifest doesn't exist.
- **Declarative lists** (data only, no code): `themes[]{theme_id, title, tokens_file}`, `icon_sets`, `locales`, `layouts`, `keybindings`, `macros` (palette actions: a titled sequence of command calls), `templates`, `chat_templates[]{template_id, match{family, model_ref_glob}, file}`, `tokenizers[]{tokenizer_id, match, files[]}` (files only). Every other list needs the plugin's `python` module or `ui` entry.
- **`recipes[].requirements{}`** holds a third-party recipe's needs as data: `min_compute_capability`, `dtypes[]`, `kernels[]`, `min_gpu_count`, `platforms[]`, `needs_sandbox`, `needs_reward`. The doctor job evaluates them with the same rules as built-in recipes (`rastai_train/capability.py`).
- **`event_handlers[]{event_type, command_id}`**: when the daemon indexes a durable event of `event_type`, it runs `command_id` as the plugin principal with `HandlerEventArgs`. `command_id` must be one of the plugin's own `commands[]`. Deliveries are tracked in `plugin_event_deliveries` (8.2).
- **`samplers[]`** is the sampler/logits-processor point (`rastai_plugin` `Sampler`). A session that uses one decodes eagerly, without the CUDA graph.
- **`sandbox_images[]{image, digest}`**: OCI images, always pinned by digest.
- **`assistant_skills[]{skill_id, title, prompt, command_ids[]}`** (Phase 2, plan §10 row 45): listed and runnable by the user; nothing interprets free text. Until then the host refuses the key (`assistant.skill@1`, 5.5).
- **Two plugins matching one model** with `chat_templates` or `tokenizers`: neither is used, and `RRS-G1007` names both.
- **Experimental, because the feature is deferred:** `data_sources[]` (streaming data, spec §33) and `tokenizers[]` with code (the gateway tokenizes in Rust with HF `tokenizers`). The host loads experimental keys only when `plugins.experimental_apis` is on (`RRS-P1003` otherwise), and registry plugins can't use them (spec §13).

### 5.3 ModelSpec op vocabulary (initial)

`embedding`, `rms_norm`, `layer_norm`, `linear`, `attention` (attribute `variant`: `mha`/`gqa`/`sliding`/`mla`), `rope`, `alibi`, `feed_forward` (`dense`/`gated`), `moe_router`, `moe_expert`, `moe` (container of router + experts + shared experts), `residual_add`, `attn_res` (experimental), `unembed`, `conv1d`, `conv2d`, `pool`, `rnn` (`lstm`/`gru`), `dropout`, `activation`, `concat`, `cross_attention`, `fusion` (`concat`/`cross_attention`/`late`), `classifier_head`, `block` (instance), `opaque`.

Each op has one golden file `fixtures/ops/<op>.json`: attributes and input shapes → output shapes, parameter count and FLOPs for one forward pass over those input shapes. Rust live stats and the Python compiler both must match it (2.4 rule 10). **FLOP convention** (stated in every golden file): FLOPs as `torch.utils.flop_counter.FlopCounterMode` counts them, 2 per multiply-accumulate of a matrix multiplication or convolution; bias adds, activations, pooling, dropout, embedding lookups and concatenation count 0. A per-token figure divides by the input's tokens. `fixtures/ops/README.md` has the format.

**The TextCNN ops (M1-18).** Sequence tensors are channels-last, `[batch, length, channels]`, the layout an embedding gives; the compiler transposes inside `conv1d` and `pool`. An op's attributes are the node's `attributes{}`; one left out takes its default.

| Op | Attributes | Shapes |
|---|---|---|
| `embedding` | `vocab_size`, `embedding_size` | token ids `[...]` → `[..., embedding_size]` |
| `conv1d` | `in_channels`, `out_channels`, `kernel_size`, `stride` (1), `padding` (0, at each end), `dilation` (1), `bias` (true) | `[batch, length, in_channels]` → `[batch, (length + 2·padding − dilation·(kernel_size − 1) − 1) / stride + 1, out_channels]`, rounded down |
| `pool` | `mode` (`max`/`mean`), `kernel_size` (left out: the whole length), `stride` (the window) | global: `[batch, length, channels]` → `[batch, channels]`; windows: → `[batch, (length − kernel_size) / stride + 1, channels]` |
| `linear` | `in_features`, `out_features`, `bias` (true) | `[..., in_features]` → `[..., out_features]` |
| `dropout` | `probability` (0 up to 1) | unchanged |
| `activation` | `function` (`relu`/`gelu`/`silu`/`tanh`/`sigmoid`/`gelu_tanh`; `gelu` is the exact form, `gelu_tanh` the tanh approximation Gemma uses, Hugging Face's `gelu_pytorch_tanh`, M2-06) | unchanged |
| `concat` | `axis` (−1, the last) | inputs in `to_input` order joined along `axis`; the other sizes must agree |
| `classifier_head` | `in_features`, `class_count` (2 or more), `bias` (true) | `[..., in_features]` → `[..., class_count]` |

Every other op is in the vocabulary only: layer 3 accepts it, and shapes are not worked out past it until its contract adds its row here. The decoder families' rows (M2-01) follow the TextCNN table. A loop in the graph needs an `rnn` graph node on it (`RRS-E2003`); each input of an op above is fed by exactly one edge or input map entry (`RRS-E2007`); a shape an op can't take is `RRS-E2002` at the edge that carries it.

**The decoder-family ops (M2-01).** Each has its golden file `fixtures/ops/<op>.json` and shares the FLOP convention above. An `attention` op holds its own projections, so its input and output are the same sequence shape. No decoder op has a bias. Attributes left out take the defaults in brackets. A head count that doesn't fit its attention variant, or a `head_count` of 0, is `RRS-E2006` at the attribute (`kv_head_count` or `head_count`), not `RRS-E2002`: a head's width may differ from `hidden_size` (Gemma 3's does), so no edge shape can state the head-count rule.

| Op | Attributes | Shapes and counts |
|---|---|---|
| `embedding` (M1-18, extended) | adds `scale` (1): each vector is multiplied by it, as Gemma 3 scales by the square root of its size | shape and count as above; `scale` changes neither |
| `rms_norm` | `size`, `scale_offset` (false: with true the learned scale is added to one, as Gemma 3 stores it), `scale_after_cast` (false: the values are normalized in float32 and multiplied by the scale in float32, then cast back to the input's dtype once, as Gemma 3 does; with true the normalized values are cast back to the input's dtype first and the scale, cast to that dtype, multiplies them there, as Llama's `LlamaRMSNorm` does. The two agree in float32 and differ by a rounding in bf16. With `scale_offset` too, one is added to the learned scale in float32, the sum is cast to the input's dtype, and then it multiplies, M2-07), `epsilon` (1e-6) | `[..., size]` → same; parameters `size`; 0 FLOPs |
| `layer_norm` | `size`, `bias` (true), `epsilon` (1e-5) | `[..., size]` → same; parameters `size`, plus `size` with `bias`; 0 FLOPs |
| `attention` | `variant` (required: `mha`, `gqa` or `sliding`), `hidden_size`, `head_count`, `kv_head_count` (`head_count`; for `mha` it must equal `head_count`, for `gqa` it must be fewer and divide `head_count`, for `sliding` it must divide `head_count`), `head_dim` (even when `rope` is set, since rotary embedding turns pairs of values; an odd one with `rope` is `RRS-E2006`, M2-06; at most `MAX_HEAD_DIM`, 4096, with or without `rope`: real heads are 64 to 256 values wide, and building a rotary op's frequencies costs `head_dim / 2` values even on the meta device, so a wider one is `RRS-E2006`, M2-07), `window` (required for `sliding`, absent otherwise), `qk_norm` (false: an RMS norm of `head_dim` on queries and on keys), `qk_norm_scale_offset` (false: with true the query and key norms add their learned scale to one, as Gemma 3 stores them; true without `qk_norm` is `RRS-E2006`, M2-06), `score_scale` (absent: `1 / sqrt(head_dim)`; a number from `1e-6` to `1e6` that multiplies `q @ kᵀ` before the softmax, as Gemma 3's `query_pre_attn_scalar ** -0.5`; outside that range, NaN or infinite is `RRS-E2006`, since a larger scale overflows the scores and the softmax gives NaN. Left out, the scores are divided by `sqrt(head_dim)`; an explicit value multiplies them, so `score_scale` = `1 / sqrt(head_dim)` can differ from leaving it out in the last bit, M2-06), `rope` (left out: no rotary embedding; otherwise the `RopeSettings` below, applied to queries and keys) | `[batch, length, hidden_size]` → same. Parameters: `hidden_size × head_count × head_dim` for the query, the same with `kv_head_count` for key and for value, `head_count × head_dim × hidden_size` for the output, plus `2 × head_dim` with `qk_norm`. FLOPs: the four projections, each `2 × batch·length × in × out`, plus the scores (`q @ kᵀ`) and the weighted sum (`@ v`), each `2 × batch × head_count × length × length × head_dim`. Those two matrix multiplications are written out as matmuls: torch's `scaled_dot_product_attention` counts 0 FLOPs under `FlopCounterMode`, so an implementation that uses it must add these two terms itself (M2-03) |
| `feed_forward` | `variant` (required: `dense` or `gated`), `hidden_size`, `intermediate_size`, `activation` (required: one of the `activation` op's functions) | `[..., hidden_size]` → same. `dense` is up, activation, down; `gated` is the activated gate times the up projection, then down. Parameters: `2 × hidden_size × intermediate_size` (`dense`) or `3 ×` (`gated`). FLOPs: two (`dense`) or three (`gated`) matrix multiplications over the leading sizes |
| `residual_add` | none | two inputs of one shape (`to_input` 0 and 1), summed: the output has that shape. Parameters and FLOPs 0. This is the one op with a fixed count of two inputs; a shape mismatch between them is `RRS-E2002` at the edge that brings the second one |
| `unembed` | `hidden_size`, `vocab_size`, `tied` (false; with true the weight is the embedding's, so the op holds no parameters of its own), `final_softcap` (absent; a number above 0 caps each logit to `cap × tanh(logit / cap)`) | `[..., hidden_size]` → `[..., vocab_size]`. Parameters `hidden_size × vocab_size` unless `tied`; FLOPs `2 × (leading sizes) × hidden_size × vocab_size` |

**`RopeSettings`** (an attention op's `rope`, not a graph node): `base` (10000), `scaling` (`none`: the default, `linear`, `llama3` or `yarn`), `factor` (1), `original_max_position` (the length the model was trained on: required, 1 or more, for `llama3` and `yarn`), and for the two scaled kinds `low_freq_factor` (1) and `high_freq_factor` (4) for llama3, `beta_fast` (32) and `beta_slow` (1) for yarn. The settings are bounded only so that no frequency, angle or yarn ramp bound can be NaN or infinite, not to a modelling rule (M2-07): `base` and `factor` finite and each `1e-6` or more, for every kind (an inverse frequency is at most about `1 / (base × factor)`, so every frequency stays below `1e12` and every angle finite in float32 for any position a 64-bit `sequence_length` allows; a large base or factor only drives frequencies towards 0, so neither has an upper bound); for llama3, `low_freq_factor` below `high_freq_factor`, both from `1e-6` to `1e6` (the band blend divides by their difference, taken in double); for yarn, a `base` other than exactly 1 (yarn divides by `ln(base)`), and `beta_fast` and `beta_slow` above 0 with `original_max_position / (beta × 2π)` a finite number above 0, computed in double (yarn takes its logarithm). `original_max_position` needs no upper bound: any whole number keeps those finite. A kind doesn't check the fields only another kind reads. Settings outside these are `RRS-E2006` at `rope`. Rotary embedding acts on each query and key head after its projection, which a separate op on the hidden sequence can't express, so the `rope` op of the vocabulary has no shapes and its settings live here; `rope` stays in the vocabulary for a later op with its own row. Rotation counts 0 FLOPs and no parameters.

**`sliding` FLOPs** count every query and key position: the window masks positions, it doesn't skip them, so a sliding layer and a full layer of one size count the same FLOPs. The window only changes values, not the golden numbers. The attention goldens (`fixtures/ops/attention.json`) count the score and weighted-sum matmuls as explicit `q @ kᵀ` and `@ v`, the convention the compiler's attention must match.

**Weights of a design (M2-01).** `weights` stays the list of `{source, family, name_mapping, prefix}` of plan section 10 row 11, which the code has since M1-18; nothing reads it differently.

**Observation point names (M2-03).** A node's main output is its observation point under the node's bare path (`conv_1`, `embedding`, `blocks.0.attention_out`). Each other output of a node is an observation point named `<node path>.<output>` (`blocks.0.attention.attention_pattern`). For a decoder family the standard points are the main outputs of these nodes: `embedding`, `blocks.<i>.attention_out` (the attention sub-layer after its norm), `blocks.<i>.feedforward_out` (the feed-forward sub-layer after its norm), `blocks.<i>.residual_out` (the block's residual stream after the block) and `final_norm_out`. The Llama family has neither `blocks.<i>.attention_out` nor `blocks.<i>.feedforward_out` until issue #337 is decided, because no norm follows its sub-layers (M2-07). The attention node `blocks.<i>.attention` adds the sibling outputs `blocks.<i>.attention.head_outputs` (per-head outputs before the output projection, for head ablation), `blocks.<i>.attention.attention_pattern` (full capture) and `blocks.<i>.attention.last_token_attention` (last-token capture). MoE adds `blocks.<i>.moe.router_logits`, `blocks.<i>.moe.expert_choice` and `blocks.<i>.moe.expert_gate_weights`; MLA adds `blocks.<i>.attention.latent_cache`; AttnRes adds `blocks.<i>.attn_res.depth_attention`. `rastai.observe()` on a model ModelSpec can't import uses `<module path>.output` (edge views).

### 5.4 How the types are generated

Each document type in `rastai-formats` is a plain Rust struct with serde derives plus one hand-written `describe_<type>() -> TypeDescription` function next to it (plain data: `FieldDescription` rows with field name, `FieldKind`, required, doc string, `secret`, `content`, `cli_position`; `secret` and `content` drive journal redaction, 5.1). A test fills a fixture and checks that the struct and its description list the same fields. The codegen binary (`rastai-formats-codegen`) walks the descriptions and writes `schemas/`, `schemas/commands/`, `schemas/events/` (from `rastai_core::event_types::EVENT_TYPES` and the payload fields in the `buf build` descriptor set, read by `tools/codegen/src/descriptor_set.rs`, 12.6), `packages/formats/src/generated/` (JSDoc `@typedef` modules), the typed command wrappers in `packages/client/src/generated/commands.js`, and `python/rastai_formats/rastai_formats/generated/` (plain `@dataclass` classes). No proc macros of our own, no schema library. A field that holds a wire type is described as `FieldKind::Proto("<package>.<Message>")` and stored as protobuf JSON (section 4). `FieldKind` adds `Json`, `Enum` and `Proto` to the plain kinds.

**When to switch to `schemars`** (owner decision 6): if more than about 20 document types make the hand-written tables a recurring review cost, the owner may allowlist `schemars` and remove it from `deny.toml`'s ban list. Until then the tables stay.

### 5.5 Extension-point capabilities

A manifest's `requires_capabilities` lists `"<name>@<major>"`. Each contribution key maps to one capability, and a plugin must require the capability of every key it uses (`plugin lint` checks it; the host refuses with `RRS-P0006` otherwise). A capability the host doesn't provide yet is refused with `RRS-P1002`. The host's table is `HOST_CAPABILITIES` and `FIRST_PARTY_CAPABILITIES` in `rastai-server/src/plugin_host/capabilities.rs`.

| Capability | Contribution key | Provided by | Status in the prototype |
|---|---|---|---|
| `commands@1` | `commands` | host | supported |
| `ui.section@1`, `ui.panel@1`, `ui.settings_page@1` | `sections`, `panels`, `settings_pages` | host | supported |
| `ui.theme@1` | `themes` | host | theme plugins end to end, with the accessibility check, from M8; refused before (`RRS-P1002`) |
| `ui.icon_set@1` | `icon_sets` | host | unsupported until M8 (`rastai.icon_set/1`) |
| `ui.locale@1` | `locales` | host | unsupported (prototype strings are English; catalog text is keyed); Phase 2 |
| `ui.macro@1` | `macros` | host | supported from M8 (M8-E05) |
| `ui.layout@1`, `ui.keybindings@1` | `layouts`, `keybindings` | host | supported |
| `templates@1` | `templates` | host | supported |
| `file.type@1`, `file.importer@1`, `file.exporter@1` | `file_types`, `importers`, `exporters` | host | supported |
| `data.converter@1` | `converters` | host | supported |
| `data.source@1` | `data_sources` | host | experimental (spec §33) |
| `train.recipe@1` | `recipes` | host | supported |
| `rl.reward_function@1` | `reward_functions` | host | supported |
| `designer.node@1` | `node_types` | host | supported |
| `events.handler@1` | `event_handlers` | host | supported (Evaluation auto-run and pins need it) |
| `inference.chat_template@1` | `chat_templates` | host | supported from M8 (files only) |
| `inference.tokenizer@1` | `tokenizers` | host | experimental (files only; code tokenizers wait for the WASM tier, Phase 2) |
| `inference.sampler@1` | `samplers` | host | supported (eager decode) |
| `sandbox.image@1` | `sandbox_images` | host | supported |
| `psychology.lens@1`, `psychology.sae_loader@1` | `lenses`, `sae_loaders` | first-party `psychology`, only while it is enabled | supported |
| `eval.metric@1`, `eval.benchmark_loader@1` | `metrics`, `benchmark_loaders` | first-party `eval`, only while it is enabled | supported |
| `inference.adapter@1` | `adapters` | host | experimental: gateway adapters are a closed Rust enum today |
| `assistant.skill@1` | `assistant_skills` | host | unsupported; Phase 2 with the tutorials (plan §10 row 45), refused with `RRS-P1002` until then |
| `compute.target@1` | `compute_targets` | host | experimental until providers arrive (Phase 3) |

That is 31 capabilities. A major version is added when an extension point changes incompatibly; the host keeps serving the previous major for 12 months after plugin API 1.0 (§13).

### 5.6 Theme tokens

The theme contract every section, plugin UI, renderer and the static viewer follows (owner decision N1). `@rastai/ui/src/tokens/` is the only place that holds color values.

**Color role keys** (fixed; a theme may set any of them, missing ones come from its `base`):

| Group | Keys |
|---|---|
| Surfaces | `background`, `surface`, `surface_raised`, `surface_sunken`, `overlay` |
| Text | `text`, `text_muted`, `text_disabled`, `text_on_accent` |
| Lines | `border`, `border_strong`, `divider` |
| Accent | `accent`, `accent_hover`, `accent_active`, `selection`, `focus_ring`, `success` |
| Data | `series_1` … `series_8`, `sequential_low`, `sequential_high`, `diverging_negative`, `diverging_zero`, `diverging_positive` |
| Canvas | `canvas_background`, `canvas_grid`, `canvas_node`, `canvas_node_border`, `canvas_node_selected`, `canvas_edge`, `canvas_edge_active`, `canvas_label`, `canvas_port` |
| Chat | `confidence_tint` (the saturated base hue of chat text shading by model confidence: the chat mixes it into `surface` at 16, 30 and 46%, as ui-design.md 4.4 sets; the built-ins use #c75300, #f0883e and #ffb070) |

**Other tokens:** typography (font families, weights, sizes, line heights; sizes are `xs` to `xl`, and the optional `xxl` is the display size for headings, which is `xl` when left out; the key is `typography` everywhere: theme files, `ThemeTokens` and `builtInTheme` in `@rastai/ui`, plugin themes and examples. No token group is called `type`, because `type` is the shared header field), density (two spacing scales), radius, motion (two durations and an easing; `ui.reduced_motion` sets both durations to 0), focus ring (width and offset) and elevation (three shadow levels), as in the `rastai.theme/1` row of 5.2.

**CSS variables are the public surface.** `applyThemeTokens(root, tokens)` sets them on the root element; components and plugin UIs read only these:
- colors `--rr-color-<role>` (underscores become hyphens: `--rr-color-surface-raised`);
- `--rr-font-ui`, `--rr-font-mono`, `--rr-font-weight-<regular|medium|bold>`, `--rr-font-size-<xs…xxl>` (`xxl` is the optional display size; a theme that leaves it out gets the `xl` value), `--rr-line-height-<body|heading|code>`;
- `--rr-space-<n>` (from the active density), `--rr-radius-<small|medium|large>`;
- `--rr-motion-fast`, `--rr-motion-slow`, `--rr-motion-easing`;
- `--rr-focus-ring-width`, `--rr-focus-ring-offset`;
- `--rr-elevation-<1|2|3>`;
- `--rr-locked-*` (below), which no theme sets.

**Locked security-UI tokens** (owner decision N7). The egress badge, the trust prompt, the permission list, the signed-out screen and the error severity colors use fixed tokens that no theme, plugin or override can change: `--rr-locked-severity-error`, `--rr-locked-severity-warning`, `--rr-locked-severity-info`, `--rr-locked-egress`, `--rr-locked-egress-text`, `--rr-locked-security-surface`, `--rr-locked-security-text`, `--rr-locked-security-danger`. They live in `@rastai/ui/src/tokens/locked.js`, one light and one dark set chosen by the theme's `base`. Only the app shell renders `EgressBadge`, `TrustPrompt`, `PermissionList` and `SignedOutScreen`; plugin UIs can't. A `rastai.theme/1` file that names a locked key fails validation (`RRS-E1003`, unknown field). `docs/security/threat-model.md` has a row for themes and plugin UIs that hide or disguise security UI.

**Renderers never pick colors.**
- `canvasColors(tokens)` returns `CanvasColors` (plain RGBA arrays) for the graph renderer; `vizColors(tokens)` returns `VizColors` for the charts.
- `GraphRenderer.setColors(colors)` and `setColors(colors)` on every viz class (`LineChart`, `BarChart`, `Heatmap`, `Histogram`, `Scatter2d`, `DataFlowView`, `VectorSpaceView`) update uniforms and buffers in place, so a theme switch never recreates a WebGL context.
- The glyph atlas takes its font from the tokens (`createGlyphAtlas(gl, font)` with `{family, weight, sizePx}`); a font change rebuilds the atlas texture only.
- `tools/checks/check-colors` fails CI on a color literal (`#rgb`, `#rrggbb`, `rgb(`, `rgba(`, `hsl(`, a named CSS color in a style) in hand-written frontend source (`apps/*/src/`, `packages/*/src/`, `plugins/*/ui/src/`) outside `packages/ui/src/tokens/`.

**Settings:** `ui.theme` is `system` (default: follow the OS light or dark preference), `light`, `dark`, `high_contrast` (the built-in high-contrast theme), or a plugin theme id (M8). `ui.density` is `comfortable` (default) or `compact`. `ui.colorblind_palette` swaps `series_*` for the colorblind-safe set.

**Later, in the plan (not M1):** theme plugins end to end with an accessibility checker in `rastai-formats` (WCAG 2.2 AA: contrast 4.5:1 for text, 3:1 for UI parts and the focus ring, 24 px targets) and a theme picker, a follow-OS built-in theme, a font assets path (M8); the built-in high-contrast theme ships before M8, and its accessibility check comes with the M8 checker; icon sets `rastai.icon_set/1` (M8); per-panel `theme_override` (M8 or Phase 2); an unsupported user stylesheet with closed shadow roots around the security UI (Phase 2).

---

## 6. Commands

### 6.1 Id convention

- **Form:** `<area>.<verb>` or `<area>.<noun>.<verb>`. Lowercase, `snake_case` segments, the last segment is a verb. Examples: `model.load`, `conversation.star`, `eval.suite.edit`.
- **Core areas** (reserved; no plugin may use them as its id): `system`, `settings`, `token`, `secret`, `storage`, `archive`, `artifact`, `project`, `file`, `document`, `workspace`, `command`, `job`, `hf`, `model`, `chat`, `conversation`, `adapter`, `gateway`, `train`, `teach`, `rlhf`, `sweep`, `recipe`, `run`, `checkpoint`, `design`, `harness`, `gym`, `sandbox`, `plugin`, `node`, `transfer`, `dataset`, `converter`, `tutorial`, `view`, `core`.
  - `view` holds UI-only view actions (`view.section.open`, `view.panel.open`, `view.window.open`, `view.palette.repeat_last`) that never reach the daemon.
  - `core` is the pseudo plugin id core sections and core panels register under in the UI (`core.lineage`; `core.assistant` in Phase 2, plan §10 row 45); never an installable plugin.
- **Plugin commands** start with the plugin id: `psychology.replay.open`, `eval.test`. Plugin ids are one id segment, `[a-z][a-z0-9]*(_[a-z0-9]+)*`: no leading, trailing or doubled underscore (`acme_tools`, never `acme_` or `my__tools`), because the plugin id is the first segment of its command ids and a `__` in it would make the MCP tool name ambiguous. They are unique among installed plugins (`RRS-P0002`; `RRS-P0004` for a command outside the plugin's namespace).
- **Generated surfaces:** CLI verb = the segments as words with `_` turned into `-` (`rastai eval suite add-conversation`), flags likewise; MCP tool name = dots replaced with `__` (`eval__suite__add_conversation`); palette entry = `title`; typed JS wrapper = camelCase of the segments (`evalSuiteAddConversation(executor, args)`, 12.4); typed Python call = `client.execute(command_id, arguments)`.
- **Kinds:** `sync` returns the result (target under 2 s); `job` returns a `job_id` at once and reports through events; `stream` returns at once and streams ephemeral events for the result (generation).
- **Stability:** every command carries `stability` (`preview`, `stable`, `deprecated`). All are `preview` until the stable commands API 1.0 subset in Phase 2. From M1, `check-schema-diff` ties every change of a command's generated schema to a change in this file (12.6). A retired command stays in `RETIRED_COMMANDS` and answers `RRS-C0007` with its replacement.
- **Undo** covers document edits only (§21). An undoable command records a forward and inverse JSON Patch on the document; `document.undo` / `document.redo` replay them.

### 6.2 Implementation shape

The registry is a plain table plus a `match`. No macros, no reflection.

```rust
// crates/rastai-core/src/commands/table.rs
pub const COMMANDS: &[CommandRow] = &[
    CommandRow { command_id: "model.load", title: "Load model", section: "inference", scope: Scope::InferenceManage, kind: CommandKind::Job, undoable: false, stability: Stability::Preview },
    // one line per core command; plugin commands come from manifests and types.json at runtime, not from this table
];

// crates/rastai-server/src/commands/dispatch.rs
// Failures are always catalog diagnostics, so there is no separate CommandError type.
pub fn dispatch(context: &CommandContext, command_id: &str, arguments_json: &str) -> Result<CommandOutput, Vec<Diagnostic>> {
    match command_id {
        "model.load" => model_commands::load(context, parse_arguments(command_id, arguments_json)?),
        "chat.send" => chat_commands::send(context, parse_arguments(command_id, arguments_json)?),
        // plugin commands fall through to the plugin host
        _ => plugin_host::forward_command(context, command_id, arguments_json),
    }
}
```

```python
# plugins/evaluation/python/rastai_eval/commands.py
def handle_command(call: CommandCall, host: PluginHost) -> CommandReply:
    if call.command_id == "eval.test":
        return start_suite_run(call, host)
    if call.command_id == "eval.result.diff":
        return diff_results(call, host)
    return unknown_command(call)
```

### 6.3 Permission scopes and principals

**Principal** = `{kind: owner | token | plugin | node, id}`, recorded on every journal entry (team mode later; §21).

| Scope | Grants |
|---|---|
| `read` | list and get non-sensitive state (models, runs, designs, nodes, settings, archive status) |
| `chat` | create conversations, send messages, use `/v1/*` endpoints with local models |
| `conversations.read` | read conversation history and gateway logs (sensitive) |
| `gateway.spend` | calls to paid third-party APIs |
| `inference.manage` | download, load, unload models; configure adapters |
| `psychology` | all `psychology.*` commands |
| `training` | `train.*`, `teach.*`, `rlhf.*`, `sweep.*`, `run.*`, `checkpoint.*`, `job.cancel` (whose handler also checks the scope of the command that started the job, 6.4) |
| `eval` | all `eval.*` commands |
| `designer` | `design.*` |
| `gym` | `gym.*`, `harness.*` |
| `sandbox.spawn` | create and remove sandboxes |
| `data` | `dataset.*`, `converter.*` |
| `project` | `project.*`, `file.*`, `document.*`, `workspace.*` |
| `plugins.manage` | install, remove, enable, disable plugins; `plugin.codegen` |
| `remote` | `node.*`, `transfer.*` |
| `secrets` | `secret.*`, `hf.login` |
| `system.admin` | settings, tokens, storage GC and recovery, archive configuration and maintenance, updates, doctor, crash reports |

The owner (cookie, socket peer, `owner.token`) has every scope. Only the owner may narrow itself to a plugin with `ExecuteRequest.acting_plugin_id` (4.2); any other principal sending it is refused with `RRS-C1005`. A plugin's `commands:[scopes]` permission is the upper bound for any command its UI or module runs (the Psychology manifest includes `inference.manage` so `psychology.sae.load` can run `model.download`). A third-party plugin also holds its own scope, `Scope::Plugin(<plugin_id>)`, written `plugin:<plugin_id>` wherever a scope is text. Scoped-token presets: `chat-only` = `chat`; `mcp-default` = `read`, `chat`, `project`.

**Plugin permissions** (the manifest's `permissions[]`, 5.2; spec §24, ADR-0015 decision 5). A plugin declares them; the trust prompt lists them in plain English with the sensitive ones marked (spec §24 lists the permissions in three lines and puts "(sensitive)" on the whole second line, so `gpu`, `weights.read` and `conversations.read` are the sensitive three); what the user granted is `plugins.granted_permissions` (8.2) and `PluginInstallArgs.granted_permissions` (6.5). Any network or data permission triggers the trust prompt, even for a declarative plugin, and an update that adds a permission asks again (back to `awaiting_trust`, 9.7). `check-names` doesn't read this table; the markers say when the host first checks each permission.

| Permission | Grants | Checked from |
|---|---|---|
| `commands:[scopes]` (M1) | the scopes (table above) of the commands its UI or module may run; the upper bound of the plugin principal, so a plugin can't escalate | M1: the plugin host and the in-process UI host (M1-32, M1-52) |
| `network:[hosts]` (M4) | network for its Python module, to the listed hosts only | M4: a module without it runs with network off (8.8, M4-E02) |
| `fs:project\|ro` (M8) | its Python module may read the open project's files (read-only) | M8: permission enforcement (M8-E02) |
| `secrets` (M8) | the `secrets` scope (above) for the plugin's own calls | M8 (M8-E02) |
| `gpu` (M8) | its jobs may hold GPU leases (`ResourceRequest.gpu_indices`, 4.1); sensitive | M8 (M8-E02) |
| `weights.read` (M8) | read a loaded model's weights and tensors (`FetchTensor`, SAE loading); sensitive | M8 (M8-E02) |
| `conversations.read` (M8) | the `conversations.read` scope (above); sensitive | M8 (M8-E02) |
| `gateway.spend` (M8) | the `gateway.spend` scope (above): calls to paid third-party APIs | M8 (M8-E02) |
| `sandbox.spawn` (M8) | the `sandbox.spawn` scope (above): create and remove sandboxes | M8 (M8-E02) |

First-party plugins (Psychology from M4, Evaluation from M5) declare their permissions from the start; they are preinstalled and granted, so the host checking them from M8 changes nothing for them.

### 6.4 Initial command catalog

Columns: **Scope**; **Undo** (U = undoable); **Kind**. Every command is `preview` (6.1). Job commands whose work runs inside the daemon use job kind `daemon_task` (9.1). The marker after each id is the milestone that registers its row, usually as an L0 stub in that milestone's contract task (M1-22, M2-12, M3-E01, M4-E01, M5-E01, M6-E01, M7-E01, M8-E01, M9-E01, M11-E01); `check-names` reads it (12.6).

**System, project and files**

| Command | Purpose | Scope | Undo | Kind |
|---|---|---|---|---|
| `system.status` | daemon, nodes, versions, protocol versions | read | | sync |
| `system.doctor` | 20 s numerical self-test of a node's GPUs against a CPU reference, as a `doctor_selftest` job (4.4, 6.7); CLI alias `rastai doctor` | system.admin | | job |
| `system.bundle` | pack logs, hardware profile, versions into one zip (6.7's allowlist; never `<config>/auth/` or `plugin-data/`). A `path` that already holds a file is refused with `RRS-C0002`: the daemon never overwrites a file it was asked to write a bundle to, so a `system.admin` token can't use this command to overwrite any file | system.admin | | sync |
| `system.hardware` | hardware profile of a node, live from its `GetHardware` (6.6) | read | | sync |
| `system.env.list` | the environments a node can run jobs in, ready or not, with their lock hashes and expected download (`EnvironmentInfo`, 6.6) | read | | sync |
| `system.env.install` | create or sync an environment for a backend; a dry run returns the plan (download size, free space); the job is a `daemon_task` that holds `EnsureEnvironment` (6.6) | system.admin | | job |
| `system.first_run.status` | the First Run's steps, each with its state and the command that moves it on, read from the node, the index, the cache and the settings; the UI never decides a step is done (6.8) | read | | sync |
| `system.update.check` / `system.update.apply` (M9) | self-update | system.admin | | sync / job |
| `system.shutdown` | stop the daemon gracefully; jobs keep running in their process groups and are reattached on the next start | system.admin | | sync |
| `system.crash_report.list` / `system.crash_report.get` (M6) | local crash reports: summaries with `issue_url` / every file as text and the zip as a `BlobRef` | read | | sync |
| `system.crash_report.record` / `system.crash_report.delete` (M6) | record a UI crash (`PanelFrame` on `RRS-U1004`) / delete a report | system.admin | | sync |
| `settings.get` | effective settings with the source of each key | read | | sync |
| `settings.set` | set one key at user or project level; writes the layer's `settings.json` (11.1) | system.admin | | sync |
| `token.create` / `token.list` / `token.revoke` | scoped API tokens. `token.create` records its principal as the new token's creator (`tokens.created_by`), and `token.revoke` also revokes every live token the revoked one made, directly or through tokens it made (8.2, R28) | system.admin | | sync |
| `token.login_code.create` | a single-use login code (expires after 60 s) for the UI start URL's `#login=<code>` fragment; called by `rastai open` over `daemon.sock` and by `rastai tunnel` over SSH (as the generated verb `rastai token login-code create`). Owner only: its session runs as the owner, so any other principal, a token or plugin holding system.admin included, is refused with `RRS-C1005` (flows/platform.md 4.1). Result `TokenLoginCodeCreateResult{code, expires_unix_ms, http_port}` | system.admin | | sync |
| `secret.set` / `secret.delete` / `secret.list` | secrets in the OS keychain or `secrets.enc` (8.5); list gives each name and its store (`SecretSummary`), never a value | secrets | | sync |
| `hf.login` | store and verify an HF token | secrets | | sync |
| `hf.license.check` | is a gated model's license accepted | inference.manage | | sync |
| `storage.usage` (M5) | disk use by category | read | | sync |
| `storage.gc` (M5) | delete unpinned blobs, old checkpoints, expired logs, plugin version folders no installed plugin uses; never `plugin-data/` (8.1) | system.admin | | job |
| `storage.vault.recover` (L2) | rebuild `vault.db` from the newest good snapshot plus every row the damaged file still reads; the fix on `RRS-S0005`; result `VaultRecoveryReport` | system.admin | | job |
| `archive.configure` (M11) | set or change the archive connection and blob target; checks TLS, the server's encryption report, and runs the archive migrations | system.admin | | sync |
| `archive.status` (M11) | state, lag per stream, last error, pending outbox rows, projects skipped by their data policy | read | | sync |
| `archive.sync` (M11) | sync now (also run by the timer, the indexer's commit and daemon start); CLI `rastai archive sync` | system.admin | | job |
| `archive.restore` (M11) | bring back a run, conversation or artifact, or `source_id` + `all`, from the archive into this daemon | system.admin | | job |
| `archive.verify` (M11) | re-hash archived blobs (BLAKE3) and compare row counts with the local index | system.admin | | job |
| `archive.purge` (M11) | physically remove tombstoned or chosen rows and objects from the archive; takes admin credentials as a `secret` argument, used once, never stored or journaled | system.admin | | job |
| `artifact.list` / `artifact.lineage` (M5) | artifact catalog, lineage graph | read | | sync |
| `artifact.pin` / `artifact.unpin` (M5) | protect from GC (emits `pin.changed`) | system.admin | | sync |
| `project.create` / `project.open` / `project.close` (M3) | project lifecycle | project | | sync |
| `project.export` / `project.import` (M3) | `.rrsproj` zip (artifact kind `project_export`) | project | | job |
| `file.open` (M3) | route a file to its handler by extension | project | | sync |
| `file.browse` (M3) | list a directory on a node (names, sizes, kinds) to open large files by path | project | | sync |
| `file.validate` (M3) | four validation layers, all diagnostics (`rastai file validate`; the daemon-free check is `rastai validate <file>`) | read | | sync |
| `file.migrate` (M3) | write an upgraded copy at the current schema version | project | | sync |
| `document.undo` / `document.redo` (M4) | undo stack of one document | project | | sync |
| `workspace.layout.save` / `workspace.layout.apply` (M6) | layouts | project | | sync |
| `workspace.keybindings.get` / `workspace.keybindings.set` (M6) | read and write the user's `<config>/keybindings.json` | project | | sync |
| `command.list` | the registry (also `ListCommands`) | read | | sync |
| `job.list` / `job.get` | jobs | read | | sync |
| `job.cancel` | cancel a job; the handler also checks that the caller holds the scope of the command that started the job, by the job's kind: `train` → `train.start`, `download` → `model.download` (M2-19), `doctor_selftest` → `system.doctor` (M2-20); any other kind, `daemon_task` included, needs `system.admin`. The row holds `training`, not `read`, because the row scope decides journaling, the update's maintenance refusal (flows/platform.md 3.1, 9.2) and what a `read`-only token reaches; a training job is M1's only job kind, and the task that registers the first job kind started under another scope revisits the row | training | | sync |
| `tutorial.list` (Phase 2) | the built-in tutorials: id, title, step count | read | | sync |
| `tutorial.check` (Phase 2) | run one tutorial step's check command with the caller narrowed to `read` and `conversations.read`; returns `{passed, actual_json}` | read | | sync |

**Inference**

| Command | Purpose | Scope | Undo | Kind |
|---|---|---|---|---|
| `model.list` | local, HF-cache and API models: in M2 the snapshots of the HF cache, with what the `models` index knows of each (6.6) | read | | sync |
| `model.inspect` | config, family, `model_type`, size, license, gated flag, model hash, replay twin, fits per GPU, from the cached snapshot's `config.json` and safetensors headers only (6.6) | read | | sync |
| `model.vocabulary` (M3) | `BlobRef` of a model's token piece table, built by the gateway's tokenizer | read | | sync |
| `model.download` | resumable HF download into the HF cache (or `url` + `hash` file entries, e.g. Neuronpedia labels), at an optional `revision` (a branch, tag or commit; default the repository's default branch); disk check first. A dry run returns the plan (files and sizes, license, gated flag, free space) and changes nothing; a gated repository downloads only after `hf.license.check` answers `accepted: true` (6.6) | inference.manage | | job |
| `model.load` (M3) | load on a node and GPU under a lease, runtime inspectable/fast | inference.manage | | job |
| `model.unload` (M3) | unload and release the lease | inference.manage | | sync |
| `model.twin.set` (M3) | map a quantized Fast model to its full-precision weights | inference.manage | | sync |
| `chat.create` (M3) | new conversation with model and settings (incognito flag) | chat | | sync |
| `chat.send` (M3) | append a user message and generate; tokens stream as `chat.token` | chat | | stream |
| `chat.continue` (M3) | extend an assistant message by `max_new_tokens` on its session (step mode, resume after a stop) | chat | | stream |
| `chat.stop` (M3) | stop generation | chat | | sync |
| `chat.regenerate` (M3) | new branch from a message (optionally from a token index, with interventions) | chat | | stream |
| `chat.settings.set` (M3) | sampling, plus the conversation's `lens` (`LensRequest`) and `interventions` (`InterventionSet`), applied to its live session; the only way interventions reach a session | chat | | sync |
| `chat.runtime.set` (M3) | Inspectable/Fast toggle (optionally which GGUF or twin) | chat | | sync |
| `chat.tensor.fetch` (M3) | `FetchTensor` for a conversation's context; returns a `BlobRef` | conversations.read | | sync |
| `conversation.list` (M3) | titles and flags | read | | sync |
| `conversation.get` (M3) | full tree | conversations.read | | sync |
| `conversation.rename` / `conversation.archive` (M3) | | chat | | sync |
| `conversation.star` (M3) | mark for datasets | chat | | sync |
| `conversation.pin` (M3) | mark as a behavior test (Evaluation picks it up) | chat | | sync |
| `conversation.delete` (M3) | permanent, from every copy: local rows, derived replays and analyses (found through lineage), remote nodes and, when configured, the archive. Result `{removed[], kept[], pending_nodes[]}`; the dry run fills the confirm dialog | chat | | sync |
| `conversation.import` (M3) | ChatGPT, Claude, OpenAI JSONL, ShareGPT, `rastai.conversation/1` | chat | | job |
| `conversation.export` (M3) | JSONL formats | conversations.read | | job |
| `adapter.list` / `adapter.configure` / `adapter.test` (M3) | third-party API adapters (an external vLLM is an OpenAI-compatible adapter) | inference.manage | | sync |
| `gateway.status` (M3) | endpoints, port, active tokens | read | | sync |
| `gateway.log.list` (M3) | gateway log rows | conversations.read | | sync |

**Psychology** (plugin `psychology`; all scope `psychology`). Sliders and toggles call the core `chat.*` commands directly from the UI (2.4 rule 12); `psychology.branch.create` reaches the gateway as `chat.regenerate`.

| Command | Purpose | Undo | Kind |
|---|---|---|---|
| `psychology.replay.open` (M4) | recompute a conversation's full view from token IDs (a `message_id`, a `/v1` `request_id`, or a rollout `trace_ref`; `observer_model_ref` for proxy replays) | | job |
| `psychology.replay.export` (M4) | write `.rrsreplay` with the summary layer | | job |
| `psychology.replay.import` (M4) | open a `.rrsreplay` | | sync |
| `psychology.live.start` / `psychology.live.stop` (M4) | per-token packets beside a chat | | sync |
| `psychology.step` (M4) | generate one token and pause | | stream |
| `psychology.tensor.fetch` (M4) | full tensor for one point and token range | | sync |
| `psychology.intervention.set` / `psychology.intervention.clear` (M4) | resolve and validate steering, concept boost, head ablation, expert force/block/swap, then call `chat.settings.set` | | sync |
| `psychology.branch.create` (M4) | rewind, intervene, regenerate | | stream |
| `psychology.branch.prefer` (M4) | save a branch pair as a DPO pair or SFT target (an inline row in `document_id`, default `data/preferences.rrsdata`; `kind`, `target_text`) | U | sync |
| `psychology.preset.save` (M4) | save interventions as a steering preset | U | sync |
| `psychology.preset.serve` (M4) | expose a preset as a gateway model name | | sync |
| `psychology.preset.distill` (M4) | train a LoRA that reproduces a preset (recipe `psychology.steering_distill`) | | job |
| `psychology.diff.run` (M4) | model diff (feature frequency, lens shifts, routing shifts, eval deltas) | | job |
| `psychology.sae.load` (M4) | load SAE weights for layers | | job |
| `psychology.sae.fit_check` (M4) | reconstruction quality after fine-tuning | | job |
| `psychology.attribution.run` (M4) | attribution graph | | job |
| `psychology.projection.run` (M4) | 2D/3D projection per layer (fit once) | | job |
| `psychology.probe.train` (M4) | linear probe | | job |
| `psychology.feature.search` (M4) | labeled features by text | | sync |
| `psychology.routing.stats` (M4) | MoE expert usage over a conversation or dataset | | job |

**Training**

| Command | Purpose | Scope | Undo | Kind |
|---|---|---|---|---|
| `recipe.list` (M5) | recipes and their availability on each node (capability matrix from the doctor job) | read | | sync |
| `train.start` | start a run: recipe + model/design + dataset (M1: a design path and a dataset path; `eval_suite_ids[]` auto-run; result `plan` is a `TrainingPlan`) | training | | job |
| `train.stop` (M5) | stop with a final checkpoint (`SignalJob STOP`); the run ends `completed`, reason `stopped`. On a chain it sends `STOP` to the running child and ends the chain `cancelled`. | training | | sync |
| `train.resume` (M5) | resume from a checkpoint (also `failed` and `cancelled` runs with a complete checkpoint) | training | | job |
| `train.checkpoint` (M5) | checkpoint now | training | | sync |
| `teach.start` (M5) | Teach it: preferred branches/SFT targets + anchors → LoRA → Verify (`TeachStartArgs`) | training | | job |
| `rlhf.start` (M5) | preference pairs → reward model → PPO chain (`RlhfStartArgs`) | training | | job |
| `sweep.start` (M5) | grid or random sweep | training | | job |
| `run.list` / `run.get` / `run.compare` (M5) | runs table, config diff, metric overlay; a pruned run shows as a stub until restored | read | | sync |
| `run.tag` (M5) | tags (emits `run.tags_changed`) | training | | sync |
| `run.rerun` (M5) | reproduce a run record | training | | job |
| `run.notebook` (M5) | write the run as a script or notebook | training | | sync |
| `run.delete` (M5) | delete an unpinned run; emits `run.deleted`, which the archive records as a tombstone | training | | sync |
| `run.import_logs` (M5) | W&B, TensorBoard, Trackio, the SDK's offline spool (`rastai_spool`) | training | | job |
| `run.external.start` / `run.external.log` / `run.external.finish` (M5) | a notebook's `rastai.init()` run: create it (the daemon writes its event log), append a batch of metric records, close it with a final state | training | | sync |
| `checkpoint.list` (M5) | per run | read | | sync |
| `checkpoint.export` (M5) | GGUF, safetensors, Ollama Modelfile (`CheckpointExportArgs`) | training | | job |
| `checkpoint.push` (M5) | HF Hub push (`CheckpointPushArgs`) | training | | job |

**Evaluation** (plugin `eval`; all scope `eval`)

| Command | Purpose | Undo | Kind |
|---|---|---|---|
| `eval.test` (M5) | run a suite on a model or checkpoint (`baseline_model` optional); CLI exits 0 passed, 1 failed, 2 errored, cancelled or refused (ADR-0020) | | job |
| `eval.checkpoint.evaluate` (M5) | run by the plugin's `checkpoint.saved` handler (auto-run; coalesces to the newest checkpoint) | | job |
| `eval.suite.create` / `eval.suite.edit` (M5) | suites | U | sync |
| `eval.suite.add_conversation` (M5) | pinned conversation → test (also from the `conversation.changed` handler) | U | sync |
| `eval.judge.calibrate` (M5) | judge agreement against hand labels | | job |
| `eval.benchmark.import` (M5) | lm-eval-harness task definitions as data | | job |
| `eval.benchmark.run` (M5) | run benchmarks, side by side | | job |
| `eval.result.list` / `eval.result.diff` (M5) | results per checkpoint; regression diff | | sync |
| `eval.vote` (M5) | record a blind A/B preference as an inline row in the project's `evals/votes.rrsdata` (journaled, undoable) | U | sync |
| `eval.elo.fit` (M5) | Bradley-Terry fit, bootstrap CIs; reads `evals/votes.rrsdata` like any preference dataset | | job |
| `eval.perplexity.run` (M5) | perplexity + bits per byte | | job |
| `eval.drift.run` (M5) | KL from base on the fixed prompt set | | job |

**Designer** (scope `designer`)

| Command | Purpose | Undo | Kind |
|---|---|---|---|
| `design.create` (M6) | blank or from a template | U | sync |
| `design.edit` (M6) | edit ops: add/remove/move node (writes `layout{}`), connect, set attribute, set train_mode | U | sync |
| `design.block.define` (M6) | turn a selection into a reusable block | U | sync |
| `design.validate` (M6) | four-layer diagnostics | | sync |
| `design.stats` (M6) | params, FLOPs/token, memory, fits per target, time estimate, layer placement | | sync |
| `design.import` (M6) | HF config.json, torch.export, ONNX → ModelSpec (opaque fallback); job kind `compile` | | job |
| `design.compile` (M6) | compile to modules, load/init weights, smoke forward (`parity_check` `off`/`smoke`/`reference`) | | job |
| `design.eject` (M6) | readable PyTorch + safetensors | | job |
| `design.export_onnx` (M6) | ONNX via `torch.onnx` (`opset`, `verify`) | | job |
| `design.diff` (M6) | diff two versions | | sync |
| `design.template.list` (M6) | templates | | sync |

**Agent Gym** (scope `gym` unless noted)

| Command | Purpose | Undo | Kind |
|---|---|---|---|
| `harness.create` / `harness.edit` (M7) | harnesses | U | sync |
| `harness.tool.toggle` (M7) | enable or disable a tool | U | sync |
| `harness.import` (M7) | MCP configs, server.json, .mcpb, Agent Skills | U | sync |
| `harness.export` (M7) | MCP config formats | | sync |
| `gym.task.import` (M7) | Harbor task directories | | job |
| `gym.start` (M7) | RL run (GRPO, GSPO, PPO) on a harness | | job |
| `gym.stop` (M7) | stop with checkpoint | | sync |
| `gym.peek.start` / `gym.peek.stop` (M7) | live peek | | sync |
| `gym.step` (M7) | hold, step or release one sandbox (`action`) | | sync |
| `sandbox.list` (M5) | sandboxes per node (scope read) | | sync |
| `sandbox.kill` / `sandbox.cleanup` (M5) | remove one / remove orphans (scope sandbox.spawn) | | sync / job |

**Plugins** (scope `plugins.manage` unless noted)

| Command | Purpose | Undo | Kind |
|---|---|---|---|
| `plugin.list` | installed plugins with their state, manifest and granted permissions (scope read) | | sync |
| `plugin.permissions` (M8) | one plugin's requested and granted permissions (scope read) | | sync |
| `plugin.install` (M8) | install a `.rrsplugin` (trust prompt; `granted_permissions`, `expected_content_hash`) | | job |
| `plugin.uninstall` (M8) | remove the plugin's version folders; its `plugin-data/` folder stays unless the argument `delete_data` is `true` (8.1) | | job |
| `plugin.enable` / `plugin.disable` (M8) | | | sync |
| `plugin.suggest` (M8) | plugins that handle an unknown file or missing node (scope read) | | sync |
| `plugin.new` (M8) | scaffold from a template (UIs are `.jsx`) | | sync |
| `plugin.dev` (M8) | load unpacked, hot reload | | sync |
| `plugin.codegen` (M8) | generate JS wrappers (with JSDoc and declarations) and Python dataclasses from the plugin's `types.json` | | sync |
| `plugin.test` (M8) | headless host + mock worker + fixtures | | job |
| `plugin.lint` / `plugin.pack` (M8) | | | sync |
| `plugin.publish` (Phase 2) | Phase 2 | | job |

**Remote** (scope `remote` unless noted)

| Command | Purpose | Undo | Kind |
|---|---|---|---|
| `node.list` / `node.status` | nodes, heartbeat, telemetry, jobs (scope read) | | sync |
| `node.pair` (M9) | SSH pairing: install binary, exchange keys, start node | | job |
| `node.unpair` (M9) | forget keys; wipe unpinned remote data (`force`) | | job |
| `node.update` (M9) | push the matching binary (`force` stops running jobs with a checkpoint) | | job |
| `node.cache.list` / `node.cache.wipe` (M9) | per-node cache | | sync / job |
| `transfer.list` / `transfer.cancel` (M9) | resumable transfers | | sync |

**Data** (scope `data`)

| Command | Purpose | Undo | Kind |
|---|---|---|---|
| `dataset.import` (M5) | detect task, build `.rrsdata` (also from a MySQL query) | | job |
| `dataset.preview` (M5) | rows, token counts, splits | | sync |
| `dataset.edit` (M5) | splits, filters, converter choice | U | sync |
| `dataset.check` (M5) | MinHash dedupe, leakage, PII | | job |
| `dataset.from_conversations` (M5) | starred conversations → dataset (`examples[]` references) | U | sync |
| `dataset.snapshot` (M5) | freeze into the blob store (JSONL or Parquet); a `mysql` source streams through a server-side cursor | | job |
| `dataset.export` (M5) | JSONL / Parquet with PII redaction, plus `croissant.json` | | job |
| `converter.list` (M5) | | | sync |
| `converter.generate` (M5) | declarative converter from the preview | U | sync |
| `converter.test` (M5) | run a converter on a sample | | job |

**Not commands:** `chat.lens.set`, `chat.interventions.set` and `gateway.tokenize` don't exist (15.11). `rastai storage rebuild-index` is CLI-only and offline.

### 6.5 Argument and result types named across docs

Types live in `rastai-formats/src/commands/`; this table lists the fields other docs rely on.

| Type | Fields other docs use |
|---|---|
| `ChatSendArgs` | `text`, `parts` (both `content`), `max_new_tokens` (per-turn override; step mode uses 1) |
| `ChatRegenerateArgs` | `from_token_index`, `interventions`; any replacement text (`content`) |
| `ChatSettingsSetArgs` | `lens`, `interventions` (plus the sampling fields) |
| `ChatRuntimeSetArgs` | `model_ref` |
| `ModelDownloadArgs` | `revision` (optional: a branch, tag or commit; left out for the default branch), `files` (optional list, e.g. SAE layers; entries may carry `url` and `hash`), `headers_only`, `commit` (M2-19: the commit the daemon's plan resolved `revision` to, set only in a download job's spec; a `model.download` caller leaves it out, 4.4) |
| `ModelDownloadPlan`, `EnvironmentInstallPlan`, `PluginInstallPlan`, `StorageGcPlan`, `UpdatePlan` | returned in `result_json` by a dry run |
| `ModelDownloadResult`, `SystemEnvInstallResult` | `plan` (`ModelDownloadPlan` or `EnvironmentInstallPlan`): a dry run returns only the plan; a real run also starts the job, whose id is in the response |
| `ModelDownloadPlan` | `model_ref` (the repository), `revision` (the commit the requested revision resolved to; the job fetches exactly it), `files[]` (each a `ModelDownloadPlanFile`: `name`, `size_bytes`; in the order fetched), `headers_only`, `size_bytes` (the files' total), `download_bytes` (still to fetch: the total less what the cache holds, whole or partial), `free_bytes` (the cache disk's free space), `enough_space` (`download_bytes` plus `storage.free_space_margin_bytes` fit in `free_bytes`), `license`, `license_url`, `gated` (M2-19: `files[]` became objects and the last six fields joined; 6.6) |
| `EnvironmentInstallPlan` | `environment_id`, `backend`, `lock_hash`, `size_bytes` (the node's `expected_download_bytes`), `free_bytes` (the disk check, first), `ready` (already ready with this lock), `enough_space` (`size_bytes` plus `storage.free_space_margin_bytes` fit in `free_bytes`) (M2-19 added the last two; 6.6) |
| `ModelDownloadFile` | a `model.download` file entry: `name`; `url` and `hash` are optional for a repository file. A file outside the repository has a `url`, and `hash` is required whenever `url` is set: a `url` without a `hash` is refused with `RRS-C0002` (the handler checks it; the schema says it in `hash`'s description) |
| `ModelSummary`, `GpuFit` | `ModelSummary` is one row of `model.list`: `model_ref`, `source` (`local`, `hf_cache` or `api`), `size_bytes`, `license`, `model_hash` and `gated` (M2-19: from the `models` index; empty and false when it has no row, and an empty `model_hash` means the snapshot isn't verified and may be partial, 6.6). `GpuFit` is one GPU's fit of `model.inspect`'s `fits[]`: `gpu_index`, `vram_bytes_needed` (an estimate: the weights' bytes plus `INSPECTABLE_OVERHEAD_PERCENT`, KV cache not included, 6.6), `fits` (that much VRAM is free on the GPU now) |
| `SystemHardwareArgs` / `SystemHardwareResult` | `node_id` (empty for the embedded node) / `node_id`, `hardware` (the `HardwareProfile` as protobuf JSON, with its self-test verdicts) |
| `SystemEnvListArgs` / `SystemEnvListResult` | `node_id` / `environments[]` (each an `EnvironmentInfo` as protobuf JSON: every environment the node can run jobs in, ready or not, as `GetHardwareResponse.environments` lists them, 4.4) |
| `SystemEnvInstallArgs` | `node_id` (optional), `backend` (one of `cuda13`, `cuda126`, `rocm` or `cpu`) |
| `SystemDoctorArgs` / `SystemDoctorResult` | `node_id` / `node_id`, `backend`, `run_id` (M2-20; empty on a dry run); the verdicts arrive as events and in `system.hardware` (6.7) |
| `SystemBundleArgs` / `SystemBundleResult` | `path` (an absolute path the user picks, outside Rastai's roots; anything already there is refused with `RRS-C0002`; 6.7) / `path`, `size_bytes` (0 on a dry run) |
| `SystemFirstRunStatusArgs` / `SystemFirstRunStatusResult` | `node_id` (empty for the embedded node) / `node_id`, `ready` (the environment and model steps are done), `model_ref` (the `hf:` ref the First Run downloads), `steps[]` (each a `FirstRunStep`) (M2-21, 6.8) |
| `FirstRunStep` | `step_id` (`hardware`, `environment`, `hf_sign_in`, `model`, `doctor` or `sae`), `state` (`waiting`, `ready`, `running`, `done`, `failed` or `not_available`), `detail` (a `Diagnostic` as protobuf JSON; left out when there is none), `command_id` and `arguments_json` (the command that moves the step on and its arguments; empty when none), `job_id` (the live job; empty when none), `progress` (0 to 1) (M2-21, 6.8) |
| `SecretSetArgs` | `name` (the keychain account name), `value` (`secret`) |
| `SecretSetResult`, `SecretDeleteArgs`, `SecretDeleteResult`, `SecretListResult` | `name` / `name` / `name`, `removed` / `secrets[]` (each a `SecretSummary`, never a value) |
| `SecretSummary` | one row of `secret.list`: `name` (the account name), `store` (`keychain` or `encrypted_file`, 8.5) |
| `HfLoginArgs` / `HfLoginResult` | `token` (`secret`) / `username` |
| `HfLicenseCheckArgs` / `HfLicenseCheckResult` | `repo_id` / `repo_id`, `accepted`, `license`, `license_url` (empty when the repository names none) |
| `ModelListResult` | `models[]` (each a `ModelSummary`) |
| `ModelInspectArgs` / `ModelInspectResult` | `model_ref` (an `hf:` ref, 8.6) / `model_ref` (with the commit its revision resolved to), `family` (the in-house family that builds `model_type`; empty when none does), `model_type` (`config.json`'s, as it is), `size_bytes`, `license`, `gated`, `model_hash` (from the `models` index; empty when no download recorded one), `replay_twin` (empty when there is none), `fits[]` (each a `GpuFit`), `config` (the model's `config.json`, as JSON) (M2-19 added `model_type`, `gated` and `model_hash`; 6.6) |
| `PluginInstallArgs` | `granted_permissions`, `expected_content_hash` |
| `PsychologyReplayOpenArgs` | `message_id` or `request_id` or `trace_ref`, `observer_model_ref` |
| `PsychologyBranchPreferArgs` | `document_id`, `kind` (`dpo`/`sft`), `target_text` (`content`) |
| `DesignCompileArgs` | `parity_check` (`off`, `smoke` default, `reference`) |
| `DesignExportOnnxArgs` | `opset`, `verify` (default true) |
| `GymStepArgs` | `action` (`hold`, `step`, `release`) |
| `NodeUnpairArgs`, `NodeUpdateArgs` | `force` |
| `TokenLoginCodeCreateResult` | `code` (`secret`), `expires_unix_ms`, `http_port` |
| `TokenCreateArgs` / `TokenCreateResult` | `name`, `preset` (`chat-only`/`mcp-default`), `scopes[]` / `token_id`, `name`, `scopes[]`, `token` (`secret`; shown once, the daemon keeps only its hash) |
| `TokenSummary` | one row of `token.list`: `token_id`, `name`, `scopes[]`, `created_unix_ms`, `created_by` (who ran `token.create`, as the journal writes a principal: `owner`, `token:<token_id>` or `plugin:<plugin_id>`, 6.3; empty text when no record names the creator, 8.2), `revoked_unix_ms` (0 while active); never the token's text |
| `TrainStartArgs` / `TrainStartResult` | `recipe`, `design_path`, `dataset_path` (M1: `classification` on a design and a dataset path), `eval_suite_ids[]` / `run_id` (empty on a dry run), `plan` (`TrainingPlan`: `recipe`, `method` (`full`/`lora`/`qlora`), `dtype` (`bf16`/`fp16`/`fp32`), `gpu_indices[]` (empty for CPU), `micro_batch`, `gradient_accumulation`, `sequence_length`, `memory_estimate_bytes`, `time_estimate_seconds`) |
| `TrainJobArgs` | a `train` job's `JobSpec.arguments_json` (4.4), not a command's arguments: `start_arguments` (`TrainStartArgs`), `plan` (`TrainingPlan`), `max_steps` (optimizer steps in the whole run; the learning-rate schedule ends there), `seed` (the run's one seed: weights, dropout, the split and the shuffle). It shares `train.start`'s schema id, whose handler builds it (M1-47) |
| `JobSummary` | one row of `jobs` (8.2), returned by `job.list`, `job.get`, `job.cancel` and `node.status`: `job_id`, `run_id`, `node_id`, `kind`, `state` (the 9.1 names as text), `error_code` (for a `queued` job it comes from the scheduler's list of held jobs, `RRS-H2006`, not from the row, whose column stays `''`; a reader of the `jobs` table itself, such as an archive export, can't tell a held job from that column, 4.4, M2-19) |
| `NodeSummary` | one row of `nodes` (8.2), returned by `node.list`, `node.status` and `system.status`: `node_id`, `name`, `transport` (`local`/`ssh`), `address`, `state` (9.2), `protocol_version`, `capabilities[]`, `last_heartbeat_unix_ms`; `NodeStatusResult` adds `telemetry` (`NodeTelemetry` as protobuf JSON) and `jobs[]` |
| `PluginSummary` | one row of `plugin.list`: `plugin_id`, `version`, `state` (9.7), `source` (`preinstalled`/`installed`/`dev`), `granted_permissions[]`, `manifest` (the `rastai.plugin/1` JSON), `diagnostics[]` (protobuf JSON `Diagnostic`s) |
| `SettingsGetResult` / `SettingsSetArgs` | `values`, `sources[]` (`SettingKeySource`: `key`, `source` (`default`/`user`/`project`/`environment`/`flag`), `project_folder`) / `key`, `value` (any JSON), `level` (`user` default, or `project`) |
| `SystemStatusResult` | `app_version`, `plugin_api_version`, `node_protocol_version`, `worker_protocol_version`, `api_packages[]`, `nodes[]` (`NodeSummary`) |
| `TeachStartArgs` | `model_ref`, `dataset_id` or picked examples (their text is `content`), `suite_ids[]`, `anchors`, `recipe` (`auto`/`sft`/`dpo`) |
| `RlhfStartArgs` | `model_ref`, `preference_dataset_id` or `reward_model_checkpoint_id`, `prompt_dataset_id`, `reward_function`, `ppo_settings`, `accept_weak_reward_model` |
| `EvalTestArgs` | `baseline_model` |
| `CheckpointExportArgs` | `checkpoint_id`, `format` (`gguf`/`safetensors`/`ollama`), `merge_adapter`, `gguf_type` (`f32`/`f16`/`bf16`/`q8_0` or a K-quant such as `q4_k_m`) |
| `CheckpointPushArgs` | `checkpoint_id`, `repo_id`, `private`, `include`, `confirm_license` |
| `RunImportLogsArgs` | `source_kind` (`wandb`/`tensorboard`/`trackio`/`rastai_spool`), `location` |
| `ConversationDeleteResult` | `removed[]`, `kept[]`, `pending_nodes[]`; items `{kind (run/artifact/dataset/eval_run/archive), id, node_id, pinned}` |
| `HandlerEventArgs` | the arguments every plugin event handler takes (`core:HandlerEventArgs` in `types.json`): `event_type`, `log_name`, `sequence`, `run_id`, `subject_id`. The handler reads details through ordinary commands, so no payload needs a JSON codec. |
| `VaultRecoveryReport` (L2) | per table: rows salvaged, skipped and kept from the snapshot; conversations to check |
| `CrashReportSummary` | `name`, `kind`, `code`, time, version, `issue_url` |
| `ArchiveConfigureArgs` | `connection` (`MysqlConnection`), `password` (`secret`; written to the keychain account `archive.mysql` only after the connection works), `objects` (target), `object_access_key`, `object_secret_key` (both `secret`; S3 only, later; keychain account `archive.objects`), `interval_seconds`, `prune_after_days` |
| `ArchiveStatusResult` | `state` (`off`, `ok`, `lagging`, `unreachable`, `misconfigured`), `lag_seconds` per stream, `pending_outbox_rows`, `last_error`, `skipped_projects[]` |
| `ArchiveRestoreArgs` | one of `run_id`, `conversation_id`, `artifact_id`, or `source_id` with `all: true` |
| `ArchivePurgeArgs` | `targets[]` (tombstoned items, or chosen ids), `admin_user`, `admin_password` (`secret`) |

**`content` fields** (5.1): every argument field that carries conversation or user-written text is marked `content` and journaled as `"<redacted>"`. That covers the `chat.send`, `chat.continue` and `chat.regenerate` text fields, `PsychologyBranchPreferArgs.target_text`, the picked-example text in `TeachStartArgs`, the inputs `eval.suite.add_conversation` copies from a conversation, and any field a plugin's `types.json` marks `content`. A new argument type that holds such text marks it in the same PR. `crates/rastai-server/tests/journal_redaction.rs` puts a marker string in every `content` field of every core command and asserts it appears nowhere in `rastai.db` or in the archive's `command_journal`.

### 6.6 The First Run's system and model commands (M2-19)

The seven commands the First Run calls (flows/platform.md 1.1–1.5), built in M2-19 on the shapes of 6.4 and 6.5. All seven stay `preview`. Shared rules first, then each command.

**Shared rules.**
- **Nodes.** `node_id` empty means the embedded node. A command reaches a node only through `nodes/` (`GetHardware`, `EnsureEnvironment`, `StartJob` through the scheduler); a node id this daemon doesn't know is `RRS-N0008`, and a call that can't reach the node fails with the link's own code (`RRS-N2008` for a local call that failed or timed out, the 9.2 codes for a node that isn't connected). The commands without `node_id` (`model.*`) work on the embedded node and the daemon's own Hugging Face cache, which are on the same machine in M2; other nodes' caches come with remote nodes (M9).
- **The Hugging Face cache** is the `hf.cache_dir` setting when set, else `hf_cache_dir` (8.1), the folder the embedded node's downloads write. `HF_HUB_OFFLINE` and `hf.offline` are read as the node reads them (`offline_requested`).
- **Inputs are untrusted and bounded before they reach a path or a URL.** A repository id is one part (`gpt2`) or two parts joined by `/` (`google/gemma-3-1b-it`), each 1 to 96 characters from `A`–`Z`, `a`–`z`, `0`–`9`, `.`, `_` and `-`, not starting with `.` or `-` and without `..` or `--`; its cache folder is `models--<name>` or `models--<org>--<name>` (8.1). A model ref keeps the repository's case as the caller wrote it, which is the case of the cache folder the job writes; the Hub's own `id` in an answer is never used for a path or a ref. A revision is 1 to 255 printable ASCII characters without a space, `\`, `?`, `#` or `%`, that the cache's `is_safe_relative_name` accepts (a branch such as `refs/pr/1` is two parts), or 40 lowercase hex characters (a commit). The plan's Hub URL is built only by the downloader's `listing_path` and `percent_encode` (`crates/rastai-node/src/downloads.rs`), which the daemon calls rather than copying. A file name of a plan or of `files[]` passes `is_safe_relative_name` and is at most 1024 bytes. Anything else is `RRS-C0002` before any request or file access. An `hf:` model ref is `hf:<repository id>` or `hf:<repository id>@<revision>` under the same rules (8.6).
- **No command names an arbitrary filesystem path.** None of the seven takes a path argument; the only path in their output is `EnvironmentInfo.path`, a folder the node made under `<data>/envs/` (or a folder its starter named). Of the M2 commands only `system.bundle` takes a path (6.4), and it refuses an existing file.
- **Hub answers are untrusted text.** The plan's Hub request (below) is read within `HUB_ANSWER_LIMIT_BYTES` (4 MiB, else `RRS-N3014`); its `sha` must be 40 lowercase hex characters and every file name and blob id in it must pass the downloader's checks (`is_safe_relative_name`, a plain id), or the plan fails with `RRS-N3017`. The listing is checked whole, before `files[]` picks from it, in the plan and in the node's `parse_listing` alike: a listing with one refused name is refused for every download of that repository, so a hostile listing can't be made usable by naming only its other files. `license` is cut to 256 bytes of printable characters (several ids joined with ", "), with control characters and bidirectional overrides removed. `license_url` comes from the card's `license_link`: an `https://` URL of at most 2048 bytes is kept whatever its host; a relative path that passes `is_safe_relative_name` becomes `https://huggingface.co/<repository id>/blob/<commit>/<path>`; anything else is dropped. Without one it is the model page `https://huggingface.co/<repository id>` for a gated repository and empty otherwise. Clients show both as text, never as markup or an unchecked link (`ui/open-link` asks first, 4.8). `config.json` in `model.inspect`'s result is the file's JSON as it is: data to show, never to run.
- **Reading the cache never follows a link out of it.** `model.list` and `model.inspect` read a snapshot entry only through a symlink whose target, resolved lexically against the entry's folder (no `canonicalize`), is `<repository folder>/blobs/<name>` with `<name>` a plain id; the blob is then opened with `O_NOFOLLOW` (Windows: a reparse point is refused) and must be a regular file by `fstat` of the open handle, so nothing can be swapped between the check and the open. A regular file in `snapshots/` (a cache made without symlinks: `HF_HUB_DISABLE_SYMLINKS`, or Windows without developer mode) is read under the same open rule. Any other entry is skipped and logged, and counts 0 bytes.
- **Secrets.** No command output, event, journal row or log line carries a secret or the Hugging Face token. The daemon reads `hf_token` only for the Hub request of a plan (optional, 8.5) and for the license check of a gated download (needed), holds it in memory for those requests only and sends it to the Hub only. `GetSecretResponse` has a generated `Debug` that prints `value`, so it is never logged or formatted (`{:?}`), in the daemon or the node; tests compare its fields.
- **Dry runs change nothing.** A dry run (`dry_run`, 4.2) of `model.download` or `system.env.install` writes no file or folder, submits no job, writes no `jobs` row, journal row or durable record, and reads no secret other than the optional `hf_token` lookup of the plan's Hub request. Its only network traffic is that one Hub request (`egress.active` `hf_api`), and `system.env.install`'s is none: it asks its node `GetHardware`.
- **Journal and events.** The two `job` commands are journaled with their arguments (no field of either is `secret` or `content`) and their result, the plan, with the job's id (4.2), and end with `command.finished` (7.3). The `read` commands are not journaled (6.3).

**`system.hardware`** (`read`, sync). Arguments `SystemHardwareArgs{node_id}`; result `SystemHardwareResult{node_id, hardware}`: the node's id and the `HardwareProfile` of a `GetHardware` call made now, as protobuf JSON, with the last self-test verdicts it holds. The profile's notes (`RRS-H0001`, `H0002`, `H4001`–`H4004`) are fields of the profile, not warnings of the command. Errors: the node codes above. No events.

**`system.env.list`** (`read`, sync). Arguments `SystemEnvListArgs{node_id}`; result `SystemEnvListResult{environments[]}`: `GetHardwareResponse.environments` as protobuf JSON, in the order the node lists them (its bundle's environments by id, then the named ones). Errors: the node codes above. No events. The First Run starts when no environment here is `ready` (flows/platform.md 1.1).

**`system.env.install`** (`system.admin`, job). Arguments `SystemEnvInstallArgs{node_id, backend}`; result `SystemEnvInstallResult{plan}` and, on a real run, the job's id in the response.
- **Plan** (`EnvironmentInstallPlan`), from one `GetHardware` call: `environment_id` and `backend` are the argument (environment ids are the backend names, 8.6); `lock_hash`, `ready` and `size_bytes` (`expected_download_bytes`) come from the listed environment; `free_bytes` is the telemetry's `disk_free_bytes`; `enough_space` compares `size_bytes` plus `storage.free_space_margin_bytes` with it. A backend the node doesn't list (one its hardware can't use, or a bundle without that lock) is `RRS-N0004` naming the environment, in a dry run too.
- **Real run.** A plan without `enough_space` and not `ready` is `RRS-S3001` before any job. Otherwise the daemon writes a `daemon_task` job's row, `running` from the start (4.4, "`daemon_task` jobs are the daemon's own"), and starts `EnsureEnvironment` with the plan's `environment_id` and `lock_hash` (4.4, "`EnsureEnvironment` from the daemon"); the node checks again and its refusals and failures (`RRS-H2001`–`H2005`, `S3001`, `S3002`, `N0004`) become the job's `error_code`. Progress is `job.progress`; the end is `job.state_changed`. A ready environment ends the job `succeeded` at once. Its end wakes the scheduler, which launches jobs waiting with `RRS-H2006` (4.4).

**`model.list`** (`read`, sync). No arguments; result `ModelListResult{models[]}`.
- **Source.** In M2 the rows are the snapshots in the Hugging Face cache, found by a scan on each call, joined with the `models` index (8.2) by `model_ref`: one row per `models--<org>--<name>/snapshots/<commit>/` (or `models--<name>/…`) whose repository folder decodes to a valid repository id and whose snapshot name is a commit, as `hf:<repository id>@<commit>`, `source` `hf_cache`. `size_bytes` is the sum of the sizes of the snapshot's entries, read by the link rule above; `license`, `model_hash` and `gated` come from the index row with that `model_ref`, and are empty and false without one. An index row whose snapshot is gone isn't listed: the list says what is on the disk. `local` (`ckpt:`, `blob:`, `design:`) and `api` rows arrive with M3. An empty `model_hash` means the snapshot isn't verified: a download that failed halfway leaves a partial snapshot (the links of the files it finished), a download a signal stopped during its hash a complete one, and another program's download one Rastai never checked; the UI shows such a row as not verified, never as a complete model.
- **Bounds.** At most 10,000 repository folders, 256 snapshots per repository and 4096 entries per snapshot are read, and at most 1,000,000 directory entries in all per call (each `readdir` entry and each link or file checked counts one); when that budget runs out the scan stops, the list holds the rows complete so far (in order, at most 10,000) and carries the warning `RRS-C0011`, and a folder or link that can't be read is skipped and logged; the scan never fails the command. A cache folder that doesn't exist is an empty list.
- **Order and size.** Sorted by `model_ref` in byte order, at most 10,000 rows: past that the list holds the first 10,000 and the warning `RRS-C0011`. No paging in M2 (no list command has it yet).
- No events; nothing is written.

**`model.inspect`** (`read`, sync). Arguments `ModelInspectArgs{model_ref}`; result `ModelInspectResult`. Nothing is written: not the index, not a cache.
- **Which snapshot.** Only `hf:` refs in M2; another kind of ref is `RRS-C0002` until M3. Without `@<revision>` the revision is `main`. A commit names `snapshots/<commit>/` directly; any other revision is read from the cache's `refs/<revision>` (at most 64 bytes, which must be a commit). Nothing is fetched: a repository, ref or snapshot the cache doesn't hold is `RRS-M2001`. The result's `model_ref` carries the commit.
- **What is read, and nothing else.** `config.json` of the snapshot, whole, at most 4 MiB (the families' `MAX_CONFIG_BYTES`), through the in-house JSON reader; one that is missing, larger, not JSON or not an object is `RRS-M1004`. `model_type` is its `model_type` string (empty when it has none or it isn't a string, at most 256 bytes). `family` is the in-house family whose `model_types` hold it (in M2 `gemma3_text` and `gemma3` → `gemma3`, `llama` → `llama`; the table is one file, `fixtures/models/families.json`, landing with the code: the daemon embeds it at build time, and the Python family registry's test checks that the registry claims exactly those model types, so no second table is kept by hand); none is `family` empty with the info `RRS-M1001` as a warning. The weights are read through their safetensors headers only (`read_safetensors_header`: the 8-byte length, then the header within `MAX_HEADER_BYTES`), never a tensor byte: with `model.safetensors.index.json` (at most 64 MiB and 512 shards, `RRS-M2006`; a shard it names that is missing or doesn't hold its tensors, `RRS-M2007`) the shards it names, else every `*.safetensors` file at the snapshot's top level, at most 512 (`RRS-M2006` past that). The headers of one model may total at most 256 MiB, counted from each file's 8-byte length before its header is read (`RRS-M2009` past that). A damaged header keeps the reader's `RRS-E60xx` code; a tensor name in two shards of an index is `RRS-M2007`, in two top-level files without an index `RRS-M2008`; no `.safetensors` file at all is `RRS-M2005` when `.bin`, `.pt` or `.pth` weights are there and `RRS-M2001` otherwise.
- **Size.** `size_bytes` is the sum of every tensor's data bytes (`data_offsets` end minus start) over those headers.
- **License, gated flag, model hash** come from the `models` index row with this `model_ref`; without one they are empty and false. The command makes no Hub request and never hashes tensor data: a model hash needs every tensor byte (8.6), so it is computed by the download job only. A snapshot another program downloaded gets its hash by `model.download` of the same commit, which fetches nothing and hashes what is there; that needs the network (for the plan) and `inference.manage`, so an offline user sees such a model without a hash.
- **Fits per GPU, an estimate.** One `GpuFit` per GPU of the embedded node's `HardwareProfile`, from one `GetHardware` call: `vram_bytes_needed` is `size_bytes` plus `INSPECTABLE_OVERHEAD_PERCENT` (15; one constant, in `rastai-node`'s `models.rs`, which the daemon's estimate and the node's lease estimate of layout 7.8 both use: the activations and buffers of an Inspectable load), rounded up, with the weights at the dtype they are stored in (no conversion assumed); the KV cache is left out, since it depends on the context length a load picks (`model.load`'s lease estimate adds it, M3). `fits` is true when that GPU's telemetry `vram_total_bytes` minus `vram_used_bytes` is at least `vram_bytes_needed`. A GPU whose self-test failed is still listed (its verdict is `system.hardware`'s). The spike measured no fit formula: its numbers are sizes (Gemma 3 1B about 2 GB) and the 15 percent is the node layout's lease constant. Since the KV cache is left out, `fits: true` is an estimate that a load can still exceed; the schema's description and the UI's label say so. A `GetHardware` call that fails gives `fits` empty and the warning `RRS-N2010` (the node didn't answer, so the result leaves that part out), not a failure: the call's own code (`RRS-N2008`, an error) goes in that warning's `{reason}`, never in `warnings`.
- **`replay_twin`** is empty in M2 (`model.twin.set` is M3).

**`model.download`** (`inference.manage`, job). Arguments `ModelDownloadArgs{model_ref, revision, files[], headers_only}`; result `ModelDownloadResult{plan}` and, on a real run, the job's id in the response. The steps, in order; each failure stops there and names its code:
1. **Arguments.** The bounds above (`RRS-C0002`). `commit` is set only by the daemon in the job's spec; a caller that sets it gets `RRS-C0002`. A `files` entry with a `url` but no `hash` is `RRS-C0002` (6.5); a `files` entry with a `url`, and `headers_only`, are `RRS-N0004` until the task that builds them (the node refuses them too, 4.4).
2. **Offline.** `HF_HUB_OFFLINE` or `hf.offline` is `RRS-N3006`, with no request.
3. **Token, optional.** `hf_token` is looked up as an optional caller (8.5): absent, a keychain that isn't answering, or a file that is `RRS-S4005` or `RRS-S4006` all mean no token here, and the code is kept for step 4.
4. **The Hub request.** One `GET /api/models/<repository>/revision/<revision or main>?blobs=true` (the downloader's listing request), with the token when there is one, under the egress purpose `hf_api`. Its answer gives the commit (`sha`), each file's name and size, `gated` and the model card's license (`cardData.license`, `cardData.license_link`). 200 goes on; 401 is `RRS-N3007`; 404 is `RRS-N3004`; 429, 5xx, a network error or an answer past 4 MiB is `RRS-N3014`; any 3xx is `RRS-N3015`. When step 3 kept `RRS-S4005` or `RRS-S4006` and the Hub answered 401 or 404, the command fails with that code instead, since a token the user saved may be the one the repository needs; when the request succeeded without the token, the code isn't put on the result (a public repository doesn't need it; the job's own `GetSecret` reports it again as the note on `download.finished`, 4.4).
5. **Plan.** `files` are the repository's files, or the requested `files[]` names in the order given (a name the listing doesn't have is `RRS-N3004` naming it); `size_bytes` their total; `download_bytes` the total less, for each file, its complete blob already in the cache (the full size) or its `.incomplete` partial (its length), read by the names the listing gave after the downloader's checks; `free_bytes` from `rastai_store::free_bytes` on the cache folder (or its nearest existing parent); `enough_space` as 6.5 says. **A dry run returns the plan here.**
6. **Disk.** A plan without `enough_space` is `RRS-S3001` (needed and free bytes in its message).
7. **License.** A `gated` repository goes on only when the license check of `hf.license.check` (flows/platform.md 1.4), run now with the token as a needed caller, answers `accepted: true`. No token is `RRS-N3007` with the fix `hf.login` (`RRS-S4004`, `S4005` or `S4006` when that lookup failed, 8.5); `accepted: false` is `RRS-N3005` with the fix `hf.license.check` and the license page; the probe's own failures keep their codes (`RRS-N3014`, `N3015`). A successful check that answers `accepted: false` is never a license. An ungated repository skips this step.
8. **Submit.** When a live `download` job (`queued`, `starting`, `running` or `stopping`) on this node already fetches the same download, the command starts nothing and answers that job's id with the plan, so a second click, or a user's restart racing an automatic resubmission, never makes a second job. The same download means the same repository (exact, as written), the same commit, and the same file set: the set of the plan's file names (a request with empty `files` is the whole listing's names), compared as sets: each name exactly, case included, and their order ignored. A request for a different file set at the same commit (Gemma Scope's layer 12 while layer 5 downloads) starts its own job. Two downloads *overlap* when they are on the same node, of the same repository and commit, and their file sets share a name (an empty `files`, the whole listing, overlaps every subset). A new job is always written `queued`; the scheduler (new code in part A) holds a queued download only while (a) an overlapping download is `starting`, `running` or `stopping`, or (b) an overlapping `queued` download has a job id that sorts before its own, comparing the ids as bytes. The ids come from `job_spec.json` and the daemon log, so a restart and an index rebuild keep them (insertion order isn't kept by a rebuild, so it isn't used); the order only breaks ties and carries no meaning of "newer" or "asked first". Among any set of overlapping queued downloads, the one with the smallest id is held by (a) at most, so it starts as soon as nothing overlapping is active, and no two overlapping downloads are ever launched while one of them is active, since the pass checks and launches under `Scheduler.launch_lock`, one job at a time. A `lost` or final holder doesn't hold. An end wakes the scheduler, so a held job starts on the pass after its holder ends and then finds the shared blobs complete and only links them. Example, ids A < B < C, A overlaps B, B overlaps C, A doesn't overlap C, all `queued`: A is held by nothing and starts; B is held by A (by (b) while A is queued, by (a) once A starts); C is held by B (b), though it shares nothing with A. When A ends, B starts and C stays held by B (a); when B ends, C starts. None waits on a job that waits on it, and none starts while an overlapping one is active. The one case where two overlapping downloads do run at once is a `lost` holder that its node reattaches (`lost → running`) after the held job started; that is safe, as follows. Two jobs on one blob would be safe anyway, since the node fetches a blob only under its file lock, checks again after taking the lock, writes `.incomplete` and renames it to the blob under the lock (`ensure_blob` and `fetch_blob`, `crates/rastai-node/src/downloads.rs` lines 607–627 and 670–682), and makes snapshot links and refs under a per-process unique temporary name and renames them into place (`link_snapshot`, `write_ref`, `temporary_sibling`, `crates/rastai-node/src/hf_cache.rs` lines 89–124); the hold only avoids a second job waiting on the lock (up to 10 minutes, `RRS-N3011`). The hold is kept, rather than letting both run, because that wait would otherwise be routine between two Rastai jobs on any large shared file, and `RRS-N3011` speaks of another program; with the hold it can arise between two Rastai jobs only in the reattach case above, which is rare enough to leave the text as it is. Otherwise a new run id, `job_spec.json` and the `queued` row (4.4, "A download from the daemon's side"); the response carries the job's id and the result the plan.

Warnings: `RRS-N3010` and the other notes arrive on `download.finished`, not on the command. Events: during the command, `egress.active` (`hf_api`); then the job's `job.state_changed`, `download.progress`, `egress.active` (`hf_download`, `hf_cdn_download`) and `download.finished`, written into the daemon log and indexed into `models` (8.2). A download of a repository another program is fetching waits on the cache's per-file locks (`RRS-N3010`). Cancelling it is `job.cancel` (its starting command is `model.download`, 6.4).

**What M2-19 doesn't change.** No new permission scope, setting or dependency; the new catalog codes are `RRS-C0011`, `RRS-N2010`, `RRS-N3016`, `RRS-N3017`, `RRS-M2008`, `RRS-M2009` and `RRS-M2010` (10.3). `ModelSpec` `weights[].source` and `family` are not written here: neither command builds or saves a ModelSpec, so the caller that resolves a model ref into a folder for a load (`model.load`, M3) records them, with the ref resolution `model.inspect` defines above (issue #334 stays open).

### 6.7 `system.doctor` and `system.bundle` (M2-20)

The two support commands of platform flow 1.6. Both need `system.admin`. Their types are in `rastai-formats/src/commands/system.rs` (6.5).

**`system.doctor`** (job). Arguments `{node_id}`: the node to test; empty means the embedded node. Result `{node_id, backend, run_id}`: the node, its `HardwareProfile.backend` (the environment pick the self-test runs in) and the run of the `doctor_selftest` job (4.4), whose id is in the response's `job_id` as for any job command. The verdicts are not in the result: they come as `hardware.gpu_self_tested` events while the job runs and in `system.hardware` afterwards.
- A node id the daemon doesn't know is `RRS-N0008`, and a node it can't reach fails with the link's own code (`RRS-N2008` for a local call that failed or timed out, the 9.2 codes for a node that isn't connected). A node that already has a live `doctor_selftest` job answers with that job and its run rather than starting a second one, so pressing the button twice runs the test once. Live is the daemon's view, as 4.4's automatic run means it: a `jobs` row for that node of kind `doctor_selftest` that isn't final, a job still `queued` in the daemon (held with `RRS-H2006`, or not yet sent) included; the daemon checks its own rows under `Scheduler.launch_lock`, never only the node's `ListJobs`.
- A dry run asks the node for `GetHardware` and returns `{node_id, backend, run_id: ""}`, with no `job_id`; it starts nothing and writes nothing.
- Detection runs at node start only (platform flow 1.2). The self-test tests the GPUs that detection found; a GPU added since needs a node restart. Flow 1.6's "GetHardware with a fresh detection" is replaced by this (14 row 33).
- Cancelling the job: `job.cancel` checks its row scope (`training`) and the scope of what started the job, which for this kind is `system.admin`, whether `system.doctor` or the automatic run started it; so a cancel needs both: 6.4's `job.cancel` map gives `doctor_selftest` → `system.doctor`, whose scope is `system.admin`. The signals the kind takes are in 4.4.
- The CLI alias `rastai doctor` runs it (15.4, `ALIASES`) and waits for the job, then prints each GPU's verdict from `system.hardware`. The node applies the verdicts before it reports the job's end (4.4), so what it prints is this run's.
- **Progress.** A job can take minutes (4.4's walk-throughs), so `rastai doctor` is never silent that long. While it waits it follows the job on `EventService.Subscribe` (the run's id and the job's id as `subject_ids`) and prints one line per GPU when its `hardware.gpu_self_test_begun` arrives (`GPU 1: testing`) and one when its `hardware.gpu_self_tested` arrives (`GPU 1: passed`, or the verdict's code and message), and one line for each `job.progress` the node sends when it kills or loses a launch and starts the next (its `message`, 4.4). While the job is `queued` it has no begun record to print, so the CLI also calls `job.get` for the job when it starts waiting and again every `JOB_WAIT_POLL_SECONDS` (2, 15.10) while the job is `queued`, and prints the job's `error_code` (`RRS-H2006` when the hold applies) with the catalog's message and fix text once, and again only when the code changes. It reads `job.get`, not the bus, because the hold's one `diagnostic.reported` may have been appended before the CLI subscribed. The daemon already republishes the node's `WatchLive` `JobProgress` as `job.progress` with subject the job id (4.4, "Progress and the end reach clients through the daemon", M2-19), so this needs no new daemon code. A verdict the node made itself is not a run-log event, so its line is that `job.progress`; the final list from `system.hardware` has every verdict.

**`system.bundle`** (sync; it was `job` until M2-20). Arguments `{path}`. Result `{path, size_bytes}`: the absolute path written and the zip's size. It is sync because the result has to name the real size and the work is small: at most `BUNDLE_MAX_BYTES` (32 MiB) read from local files and written once, within the 2 s target of a sync command (6.2) on a normal disk.
- **`path`.** The daemon refuses with `RRS-C0002`, naming `path`: a path that isn't absolute; one whose last component is empty, `.` or `..`; one whose parent isn't an existing folder; one where anything exists (`symlink_metadata`, so a dangling symbolic link counts); and one inside Rastai's own roots. The roots check compares canonical paths: the canonical parent (`std::fs::canonicalize`) must not equal or lie under the canonical path of any of `<config>`, `<data>`, `<state>`, `<cache>` and `<runtime>` (8.1) that exists, compared by components, without regard to case on macOS and Windows, whose usual filesystems ignore it. So a symbolic link in the parent can't lead the file into a root. The CLI's `rastai doctor --bundle [<path>]` is `system.bundle`. Talking to a local daemon (its socket) the CLI makes a relative path absolute against its own working folder before the call, and with no value it sends `<working folder>/rastai-bundle-<yyyymmdd>T<hhmmss>Z.zip` (UTC); talking to a daemon by URL (another machine, `rastai tunnel`) it refuses a relative path or a missing one, because its working folder means nothing there.
- **How it is written.** The zip is built in memory, then written under the canonical parent: `<name>.<16 random base32 characters>.partial`, created new (it never opens an existing file) with mode 0600, written, fsynced, then hard-linked to `<name>` (a link fails if the name exists by then, `RRS-C0002`), the `.partial` name removed and the folder fsynced. So `path` is either absent or the whole zip. A filesystem that refuses hard links (FAT, exFAT, many SMB mounts) fails the link with another error; the daemon then removes the `.partial` file and writes `path` itself, created new with mode 0600, fsynced, and removed on any failure. On such a filesystem the guarantee is weaker: a daemon killed during that write leaves a partial file at `path`. Its end-of-central-directory record is written last, so `list_zip_entries` refuses it (`RRS-E5007`), and a retry with the same path is refused with `RRS-C0002` until the user deletes it. A full disk is `RRS-S3002`, any other write failure `RRS-S3005`; the `.partial` file is removed on any failure, and one a killed daemon leaves beside `path` is not cleaned up (a known limit, the same as a browser's partial download). The canonical parent is resolved once and every name is created under it; std has no `openat` or `linkat`, so a same-user program that swaps the parent folder between the check and the create can still redirect the file (14 row 35; threat model assumption 1).
- **A dry run** checks the arguments and returns `{path, size_bytes: 0}` without reading or writing anything.
- **What is read: an allowlist.** The daemon opens these files and no others:
  - the log files `<state>/logs/daemon.jsonl`, `daemon.1.jsonl`, `daemon.2.jsonl`, `node.jsonl`, `node.1.jsonl` and `node.2.jsonl` (the current file and the `BUNDLE_ROTATED_LOGS` (2) newest rotated ones; a missing one is listed as skipped);
  - `<data>/node/hardware_profile.json`;
  - `<data>/runs/<run_id>/stderr.log` for the failed jobs' runs below.
  The daemon also includes four answers it computes itself: the `system.status` result, the `settings.get` result, the embedded node's `GetHardware` response, and the failed-jobs list from the `jobs` index. Nothing else is opened: never `<config>/auth/` (`secrets.enc`, `secrets.key`, `owner.token`), `<data>/plugin-data/`, `rastai.db`, `vault.db` or their snapshots, blobs, other run files, environments or the Hugging Face cache. The allowlist is a fixed list in the code, not a pattern, and every file goes through one opener.
- **The failed jobs.** The `BUNDLE_FAILED_JOBS` (10) newest jobs (by `job_id`, whose ids sort by time, 8.6) whose state is `failed`, whose `run_id` is a run id (`run_` and 26 Crockford base32 characters, 8.6) and whose node is the embedded node. A run's `stderr.log` is shared by every job of the run (later jobs append to it), so the stderr entry is per run, taken once per run, and may hold an earlier job's lines. Remote nodes' stderr isn't fetched (M9).
- **Opening a file safely** (`open_regular_file` in `rastai-server`'s `support_bundle.rs`, one opener for every file above; std only, the shape of `secrets_file.rs`'s `read_private_file`, M2-18).
  - *The steps.* (1) `std::fs::symlink_metadata` of the path must say regular file: a symbolic link, a folder, a FIFO, a socket or a device is refused (`symlink` or `not_a_regular_file`) before any open, so opening a FIFO can't wait for a writer. For a `stderr.log`, the run folder's `symlink_metadata` must say folder, not a symbolic link. (2) `File::open`, read-only. (3) The open handle's `metadata()` (an `fstat`) must say regular file, and on Linux and macOS its device and inode (`std::os::unix::fs::MetadataExt::dev` and `ino`) must equal those of step (1); a file swapped between the check and the open is refused `symlink`.
  - *What stays open.* A FIFO swapped in for the file between step (1) and step (2) still blocks the open, and a run folder swapped for a link in that window can still choose the file read (the device-and-inode check then compares the swapped file with itself). Both need a program of the same OS user, which threat-model assumption 1 puts out of scope, as `secrets_file.rs` already accepts. Closing them would take `O_NONBLOCK` and `O_NOFOLLOW` (std has no source for their values, and they differ by platform) or `openat` (std has none): a new dependency or `unsafe` beyond ADR-0033, which this contract doesn't take (14 row 35). `rastai-store`'s `libc` stays the one `statvfs` call.
  - *Windows* (tier 2). Steps (1) to (3) without the device-and-inode check (std's file-index API isn't stable); step (1) also refuses a reparse point. Windows has no FIFOs in the file namespace (named pipes live under `\\.\pipe\`), so an open can't block that way. The swap window is the same as above.
  - A file that fails is listed as skipped with its reason and the bundle goes on. A file is read once into memory, up to the size it had when opened and the entry's cap: a log that grows while it is read is cut at that size, at the last whole line, and a file that shrinks gives what was there.
- **The entries**, in this order, with fixed ASCII names (no absolute path, no `..`, no backslash; the only variable part of a name is a run id, which must match 8.6's form):

| Entry | Content | Cap | Text rules (below) |
|---|---|---|---|
| `manifest.json` | `{"format_version": 1, "created_unix_ms", "app_version", "about", "entries": [{"name", "source", "size_bytes", "cut", "lines_dropped"}], "skipped": [{"source", "reason"}]}`. `about` is a fixed sentence: the bundle holds log lines, hardware details, file paths (with the home folder written as `~`, the paths in tracebacks included), host names and model names, and nothing from `<config>/auth/` or `plugin-data/`. `source` is the file with its root written as 8.1's placeholder (`<state>/logs/daemon.jsonl`) or the answer's command (`system.status`); `cut` is true when the entry was cut at its cap; `lines_dropped` counts the lines the text rules removed; `reason` is a fixed word (`missing`, `not_a_regular_file`, `symlink`, `unreadable`, `over_total_cap`) | | 1 |
| `versions.json` | the `system.status` result | | 1, 3, 4, 5 |
| `settings.json` | the `settings.get` result | | 1, 3, 4, 5 |
| `hardware/hardware_profile.json` | the file, parsed with `read_json` and written back pretty; a file that doesn't parse is skipped `unreadable` | `HARDWARE_PROFILE_MAX_BYTES` (1 MiB) | 1, 3, 4, 5 |
| `hardware/hardware.json` | the `GetHardware` response in the protobuf JSON mapping | | 1, 3, 4, 5 |
| `logs/daemon.jsonl`, `logs/daemon.1.jsonl`, `logs/daemon.2.jsonl`, `logs/node.jsonl`, `logs/node.1.jsonl`, `logs/node.2.jsonl` | the end of each log file, from the first whole line | `BUNDLE_LOG_TAIL_BYTES` (4 MiB) each | 1, 2, 3, 4, 5 |
| `failed-jobs/jobs.json` | `[{"job_id", "run_id", "kind", "state", "exit_code", "error_code"}]` from the `jobs` index, newest first | | 1, 3, 4, 5 |
| `failed-jobs/<run_id>.stderr.txt` | the last `CRASH_REPORT_STDERR_TAIL_LINES` (50) kept lines of the run's `stderr.log` | `BUNDLE_STDERR_TAIL_BYTES` (64 KiB) read from its end | 1, 6, 4, 5 |

  When the entries together would pass `BUNDLE_MAX_BYTES` (32 MiB), the oldest rotated logs are left out first (`node.2`, `daemon.2`, then the `.1` files), each listed as skipped with `over_total_cap`. The compatibility-matrix row of flow 1.6 joins when `release.json` exists (M9); the output of a failed environment check (`RRS-H2003`) isn't stored anywhere yet, so the bundle can't include it (14 row 31).
- **The text rules** (`bundle_text.rs` in `rastai-server`, with the fuzz target `bundle_text`, 12.5), applied in the order listed for each entry above:
  1. *Characters.* Bytes that aren't UTF-8 become U+FFFD; control characters other than tab and line feed, DEL, the C1 controls and the bidirectional overrides (U+202A to U+202E, U+2066 to U+2069) are removed.
  2. *Log lines.* Each line must be one JSON object; a line that isn't is dropped and counted. The fields `text`, `prompt`, `content`, `parts_json` and `arguments_json` are dropped wherever they are. This rule is for the `.jsonl` logs only, never for the multi-line JSON entries.
  3. *Field names.* In a JSON entry (parsed, changed, written back), the value of any field whose name contains `token`, `secret`, `password`, `passwd`, `api_key`, `apikey`, `cookie`, `authorization` or `credential` becomes `"<redacted>"`. This over-redacts names such as `tokens_per_second`, which is harmless.
  4. *Shapes.* In every string: `hf_` followed by 30 or more letters and digits; `sk-` followed by 20 or more letters, digits, `-` and `_`; `ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_` or `github_pat_` followed by 20 or more letters, digits and `_`; `AKIA` or `ASIA` followed by 16 capital letters and digits; a run of 64 or more hex digits not right after `blake3:` (this also hides SHA-256 digests, which is harmless); the word after `Bearer ` or `Basic `; the user and password of a URL (`scheme://<redacted>@host`); and a URL's query string (`?<redacted>`, which also covers a signed download link) all become `<redacted>`.
  5. *Home folder.* The user's home folder is written as `~`.
  6. *Tracebacks.* A `stderr.txt` keeps only three kinds of line; everything else is dropped. Each is matched against the whole line, and every pattern is ASCII only: an identifier is `[A-Za-z_][A-Za-z0-9_]*` (ASCII letters, digits and `_`, not starting with a digit), so a Python name with other letters doesn't match and its line is dropped.
     - The line `Traceback (most recent call last):` exactly.
     - A frame line matching `^  File "[^"]*", line [0-9]+, in ([A-Za-z_][A-Za-z0-9_]*|<module>|<lambda>|<listcomp>|<dictcomp>|<setcomp>|<genexpr>)$`. Its path is kept, then goes through rules 4 and 5, so the home folder is written as `~` (`  File "~/.local/share/rastai/envs/cpu-0123456789ab/lib/python3.12/site-packages/torch/nn/modules/module.py", line 1736, in _call_impl`); the manifest's `about` sentence says the bundle holds file paths, these among them.
     - The exception line that ends a traceback (the first line after its frames that isn't indented): only its type is kept, the text before its first `:` (or the whole line when it has none), and only when that text matches `^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)*$` (`torch.OutOfMemoryError`); otherwise the line is dropped, because an exception's message, a printed data row or a C++ `terminate called` line may quote data.

     When nothing survives, the entry holds the one line `no traceback lines in the end of stderr.log`.

  These are the crash-report rules of platform flow 11.1 with one difference: a crash report also removes any value equal to a stored secret, which the bundle can't do without reading `<config>/auth/`; the bundle relies on rules 3 and 4 instead. Settings hold no secrets by contract (5.1); `settings.json` goes through the rules anyway.
- **The zip** (`write_small_zip`, the in-memory wrapper over `write_zip_stored`, `rastai-formats/src/zip/writer.rs`; control-plane layout 4.5). Every field is fixed, so the same inputs give the same bytes and every unzip tool reads the result:
  - each local header: version needed 10 (1.0, stored), general-purpose flags 0 (names are ASCII, so bit 11 isn't needed, and no data descriptor follows: the CRC-32 and sizes are in the header, because `write_zip_stored` reads each source twice), method 0 (stored), DOS time 0x0000 and date 0x0021 (1980-01-01 00:00) for every entry, the CRC-32 from `crc32.rs`, compressed size = uncompressed size, no extra field;
  - each central record: version made by 0x0014 (2.0, MS-DOS), the same fields as its local header, comment length 0, disk number start 0, internal attributes 0, external attributes 0, and the exact offset of its local header;
  - the end-of-central-directory record: disk numbers 0, entries on this disk = total entries, the central directory's size and offset, comment length 0, and nothing after it; no encryption.
  M2 writes no ZIP64 (it joins with the streaming writer, control-plane layout 4.5 step 4): until then an archive that would need it (an entry or offset at 0xFFFFFFFF bytes or more, or more than 65,535 entries) is refused with `RRS-E1008` before anything is written, which the bundle's 32 MiB cap never reaches. `RRS-E1008` also refuses a name `list_zip_entries` would refuse (`RRS-E5001`'s rules: empty, absolute, `..`, a backslash, a drive letter), a duplicate name and a source whose bytes differ from its declared size.
- **Tests.** A bundle is written and listed with `list_zip_entries`, which must give exactly the expected names and sizes, and each entry read back with `copy_zip_entry` gives the same bytes. Every file under `<config>/auth/` and `<data>/plugin-data/` of the test's home holds a marker byte string, and the marker must appear in no entry and nowhere in the zip's bytes. The opener records each path it opened, and the list must equal the allowlist's files that exist. A FIFO named like a log file is skipped `not_a_regular_file` without the command waiting.
- **Secrets.** No value of `secrets.enc`, the owner token, a job token or a session token can reach the bundle, because none of the files that hold them is opened and no log may hold a secret (8.5: "Secrets never enter `.rrsproj`, logs, events, the journal or the archive"); the text rules are the second line of defence for a token a user pasted somewhere it got logged.

### 6.8 `system.first_run.status` (M2-21)

The First Run's one status (ui-design §7 request R1; flows/platform.md 1.1): each step's state and the command that moves it on, read from state at every call. `apps/web` shows the steps and runs the commands they name; it never decides that a step is done, which model to download or whether a GPU is usable. The First Run keeps no done flag: what a step reads is what its own command left (a ready environment, a verified snapshot, a self-test time), so after a crash part-way the next call resumes where it stopped. The CLI and MCP get the same answer (`rastai system first-run status`).

**`system.first_run.status`** (`read`, sync, `preview`). Arguments `SystemFirstRunStatusArgs{node_id}` (empty: the embedded node). Result `SystemFirstRunStatusResult{node_id, ready, model_ref, steps[]}`, each step a `FirstRunStep{step_id, state, detail, command_id, arguments_json, job_id, progress}`.
- **What it reads, and nothing else.** One `GetHardware` call to the node (the `HardwareProfile` with its `notes` and `self_tests`, and `environments[]`); the `jobs` index rows of the node and the scheduler's list of held jobs, as `job.list` reads them; the command journal's `system.env.install` rows (their arguments and job id, 4.2); the `job_spec.json` of the node's `download` jobs (4.4); the Hugging Face cache, by `model.list`'s scan and link rule (6.6) limited to the two First Run repositories, joined with the `models` index; the resolved settings `inference.default_model` and `inference.small_model` (11.1); and whether `hf_token` is stored, by name only, as `secret.list` finds it (8.5). It makes no Hub request, reads no secret value, writes nothing, starts nothing and is not journaled (6.3). No events.
- **Errors.** The command fails only with the node codes of 6.6 (`RRS-N0008`, `RRS-N2008` and the 9.2 codes), since every step starts from the profile. Anything else is a step's state. The model commands work on the daemon's own Hugging Face cache (6.6, M2), so for another node (M9) the model step still reads that cache.
- **No usable GPU.** The node has no usable GPU when its `HardwareProfile.backend` is `cpu`, or when every GPU in `gpus` has a `self_tests` verdict with `usable` false (4.4, "How the result is used"). This is the one place the rule is applied.
- **`model_ref`**, the model the First Run downloads: `inference.small_model` on a node with no usable GPU, else `inference.default_model` (11.2: `hf:google/gemma-3-270m-it@main` and `hf:google/gemma-3-1b-it@main`). When the other one's model step would be `done` (below) and this one's wouldn't, `model_ref` is the other, so a model already downloaded is never asked for again. A test points the First Run at a fixture model by setting these two keys. Each must be an `hf:` ref by 8.6 and 6.6's bounds; one that isn't (an empty value included) makes the model step `failed` with `RRS-C0012` naming the key, and `model_ref` is then that key's value as it is.
- **`ready`** is true when the `environment` and `model` steps are `done`: Chat can start (the outcome card's readiness, ui-design §6.2). The doctor's verdicts don't gate it: a node whose GPUs failed runs on the CPU (4.4).

**States.** `waiting`: an earlier step has to finish first; `command_id` is empty. `ready`: `command_id` with `arguments_json` starts the step. `running`: the step's live job (`queued`, `starting`, `running` or `stopping`) is `job_id`, with `progress`; `command_id` is `job.cancel` with `{"job_id": "<job_id>"}`, and a job held with `RRS-H2006` has that code as `detail`. `done`: nothing to do; `detail` may carry a note. `failed`: the step's last job ended `failed` (a `cancelled` one leaves the step `ready`); `detail` is that job's `error_code` as a catalog diagnostic with its fix, and `command_id` runs the step again. `not_available`: the step's command isn't in this version; `detail` is `RRS-C0010` naming it. `detail` is a `Diagnostic` in the protobuf JSON mapping, left out when there is none. `arguments_json` is compact JSON, `""` when `command_id` is. `progress` is the last fraction the daemon relayed for the live job (`job.progress`'s `fraction`, or `download.progress`'s `bytes_done / bytes_total`), kept in memory per live job; 0 before the first one and after a daemon restart until the next.

**Steps, always all six, in this order.**
1. **`hardware`**: always `done` (the profile was just read), with no command. `detail` is `RRS-H0001` (info) on a node with no usable GPU, which the checklist says plainly with `model_ref`'s offer; else the profile's first note of severity warning (`RRS-H0002`, `H4001`, `H4003`, `H4004`), else none. Pairing a GPU box (flow 1.1's other offer) is `node.pair`, which arrives with M9; until then the step names no command for it.
2. **`environment`**: the `environments[]` entry whose `environment_id` is the profile's `backend`. `done` when it is `ready`. Else `running` when a `system.env.install` job for this node and that backend (its journal row) is live; else `failed` when the newest such job ended `failed`; else `ready` with `system.env.install` and `{"node_id": "<node_id>", "backend": "<backend>"}`. Its size before starting is that command's dry run (`EnvironmentInstallPlan.size_bytes`, 6.6), one per entry of `system.env.list` for the sizes per backend; the status repeats no size.
3. **`hf_sign_in`**: `done` when `hf_token` is stored; else `ready` with `hf.login` and `{}` (the token is the user's to type; the arguments name nothing). It never waits and doesn't gate `ready`: whether the model needs a token is the download plan's `gated`, and whether its license is accepted is `hf.license.check`'s answer (flow 1.4); both need the Hub, which this command never asks. `model.download` itself refuses a gated download without them (`RRS-N3007` with the fix `hf.login`, `RRS-N3005` with the fix `hf.license.check`, 6.6 step 7).
4. **`model`**: the repository and revision of `model_ref` (`hf:<repository>@<revision>`; `main` when it has none). `done` when the cache holds that repository's snapshot at the commit `refs/<revision>` names (or at the revision itself when it is a commit) and its `models` row has a `model_hash`: a verified download, as `model.list` shows it (6.6). Else `running` when a `download` job whose `job_spec.json` names that repository is live; else `failed` when the newest such job ended `failed`; else `ready` with `model.download` and `{"model_ref": "<repository>", "revision": "<revision>"}`. It never waits for the environment: downloads are node-native and run beside the install (flow 1.1). Its size, license and gated flag before starting are that command's dry run (`ModelDownloadPlan`), as the checklist shows them; the status repeats none of them.
5. **`doctor`**: `done` when the profile's `self_test_unix_ms` isn't 0, with `detail` the first verdict whose `usable` is false (its `RRS-H1xxx` diagnostic, or the pick's `RRS-H4004`), else none. Else `running` when a `doctor_selftest` job of the node is live (the daemon's automatic run included, 4.4); else `waiting` while the `environment` step isn't `done` (the self-test runs in the environment); else `failed` when the newest `doctor_selftest` job of the node ended `failed`; else `ready` with `system.doctor` and `{"node_id": "<node_id>"}`. A node without GPUs runs it too, as the CPU check (6.7).
6. **`sae`**: `not_available`, `detail` `RRS-C0010` naming `psychology.sae.load`, until the Psychology plugin's command arrives (M4), whose contract changes this step.

"Newest" is by `job_id`, whose ids sort by time (8.6). A step's `node_id` in `arguments_json` is the result's `node_id`, so a caller runs exactly what the status names.

**Tests** (with the code). On a fake node and a temporary cache and index: a fresh CPU node (hardware `done` with `RRS-H0001`, `model_ref` the small model, environment and model `ready`, doctor `waiting`, sae `not_available`, `ready` false); an install and a download live at once (both `running` with their job ids); a held doctor job (`running` with `RRS-H2006`); a failed download (`failed` with its code); a verified snapshot (model `done`) and an unverified one (still `ready`); a GPU node whose GPUs all failed (`model_ref` the small model); the default model already downloaded on such a node (`model_ref` stays the default); a bad setting (`RRS-C0012`); a daemon restarted mid-download, then the status again (the job resubmitted by 4.4 is `running`); and the call makes no Hub request (a fake Hub that fails every request) and writes nothing.

---

## 7. Events

### 7.1 Event-log record (`runs/<run_id>/events.log`)

- **One writer:** the job, or the daemon's chain driver for a chain run (Teach it, RLHF, sweeps), which has no job of its own (`record_chain_event`). The node tails the file. For the embedded node the daemon and the worker share one `events.log`; a remote run gets a daemon mirror, written before indexing.
- **The daemon's own log** is `<data>/daemon/events.log`, same frame format, rolled into `events-<n>.log` segments at 256 MiB. It holds every durable record the daemon makes (`lineage.linked`, `run.tags_changed`, `pin.changed`, `run.deleted`, `conversation.deleted`, `chain.*`, `archive.*`, ...), so `rebuild-index` restores them. Its ack is `log_cursors.acked_sequence` (8.2).
- **What each log may carry.** A run's log is written by the job (worker and plugin code) and, for a remote run, mirrored from another machine, so the daemon treats it as untrusted: nothing in it may change another run's rows or the daemon's own tables. Each record must name the log's run (`run_id`), and its payload must be one whose emitter in 7.3 is the worker, the job's plugin code or the chain driver: in M1 `run.state_changed`, `run.metrics`, `checkpoint.saved`, `artifact.created`, `diagnostic.reported` and plugin events; in M2 `hardware.self_test_started`, `hardware.gpu_self_test_begun` and `hardware.gpu_self_tested`, which only a `doctor_selftest` run's log may carry (the indexer refuses them in any other run's log with `RRS-S2004`, and stores nothing from them: the node reads them, 4.4); each later milestone's contract PR adds its own (`run.imported`, `checkpoint.resumed`, `train.preempted`, `chain.step_*`, `gateway.request_logged`, `gym.*_finished`, `eval.*`, `dataset.check_finished`). Nor may a record reach a row outside its run through the ids it names. A `checkpoint.saved` names a `ckpt_` id (8.6) that no other run owns. An `artifact.created` names an `art_` id; when that artifact already exists (another run or the daemon may have made it) the record must repeat it exactly, so it changes no row: every column (kind, hash, size, home node and `created_unix_ms`, the record's time), its home copy and each parent's lineage row are already there. Each parent's relation must be one whose child is an artifact (`pair_from`, `dataset_of`, `diff_of`, `replay_of`, `analysis_of`, `evaluated_by`, `exported_as`; 8.2): `checkpoint_of` comes only from `checkpoint.saved`, and `branch_of` and `trained_on` children are linked by the daemon. A parent may be another run's checkpoint or any other id, since the row's child is always the record's own new artifact. Every other durable type is the daemon's and only its own log carries it, `job.state_changed` among them (the daemon makes it from the node's heartbeats); ephemeral types are in no log. The indexer refuses a run-log record that breaks a rule with `RRS-S2004` and never applies it. The log then counts as damaged at that record, as at a corrupt frame, rather than the record being skipped: its frame is whole, so a faulty or hostile job wrote it on purpose, and a skip would quietly drop what the job said. Nothing of the record's batch commits and the ack stays before it; the tail indexes the records before it again, stops reading that log and reports `RRS-S2004` (after a restart it stops there again), and the rebuild ends that run's log there with `RRS-S2004` in its report and goes on with the next run. Only that run's indexing stops; its files are left as they are.
- **Only durable events are written to a log.** Ephemeral events go over `WatchLive` and the bus and may be dropped under backpressure.
- **File header:** 8 bytes, ASCII `RRSEVLG1`.
- **Frame:** `body_length: u32 LE` | `checksum: u32 LE` (CRC-32/IEEE of the body, the same as Python's `zlib.crc32`; one in-house table in `rastai-formats/src/crc32.rs`, shared with zip) | `body` (protobuf `rastai.events.v1.EventRecord`).
- **Recovery:** a torn or bad-checksum frame at the end of the file is truncated (the writer died mid-write; `RRS-S2001`, info). A bad frame anywhere else is corruption: `RRS-S2002`. A bad frame is at the end when only zeros follow its start or, for a checksum mismatch, when only zeros follow its declared end: it ends exactly at the end of the file, or a power cut kept its header but zeroed its body and the block after it. A frame whose checksum matches but whose body isn't a version-1 `EventRecord` is always corruption. A frame whose declared end lies past the end of the file is the torn tail (or, to a live tailer, a frame still being written), and so is a checksum mismatch at the end, unless a whole, checksum-valid, version-1 frame with a later sequence lies in the 1 MiB after its header: one write per frame means a crash tears only the last frame, so such a frame proves the length is damaged, and the bad frame is corruption. When the bytes after the header start as the record the frame should hold (`format_version` 1, the expected `sequence`), a candidate may start only where one of that record's top-level fields ends: a frame inside a field is the record's own text quoting one and proves nothing, so a torn record that quotes a frame stays a torn tail. Otherwise every byte offset in that 1 MiB is a candidate. The search runs at most 4 MiB of candidate bodies through CRC-32 in all; that bounds its time as the 1 MiB bounds its memory, and a search that runs out finds nothing. A candidate is only evidence, never read as a record. The cost: a damaged length on the last frame, or one whose next whole frame lies further than 1 MiB away or past the 4 MiB budget, is cut off as a torn tail, losing the records from it to the end of the file. Readers stop at a torn tail and leave the file alone; only the writer truncates it, when it opens the log for append. A log that can't be opened or read (a missing file, a permission, an I/O error) is `RRS-S0006`; a failed write is `RRS-S3005`, or `RRS-S3002` for a full disk.
- **fsync:** after every state change and checkpoint event; metrics are batched and fsynced at least once a second.
- **Full disk:** the worker keeps `runs/<run_id>/events.log.reserve` (1 MiB of zeros) and frees it on ENOSPC, so the records that pause the run still fit; a log it can't write at all ends the job with exit 4 (`RRS-S3002`).
- **The archive copies frames verbatim** (8.7): key `source_id`, `log_id`, `sequence`; the protobuf body and its CRC. A restore rewrites the frames, checks every CRC and indexes them through the normal path.

| `EventRecord` field | Type | Meaning |
|---|---|---|
| `format_version` | uint32 | 1 |
| `sequence` | uint64 | 1, 2, 3 … per log, no gaps (`RRS-S2003` on a gap) |
| `run_id`, `job_id` | string | |
| `emitted_unix_ms` | int64 | writer's clock |
| `event_type` | string | name from 7.3 |
| `event_class` | EventClass | always DURABLE in a log |
| `payload` | `EventPayload` | the typed payload, or `PluginEventPayload` (one `oneof`, 4.3) |
| `blobs` | repeated BlobRef | large data lives in the blob store; events carry the hash |

**Ack:** the daemon stores `runs.acked_sequence` (run logs) or `log_cursors.acked_sequence` (its own log) in `rastai.db` after it indexes a record, in batches of `INDEX_BATCH_RECORDS` (256) or `INDEX_BATCH_MS` (100). After any reconnect it calls `WatchRunEvents(run_id, after_sequence = acked_sequence)`.

### 7.2 Bus event (daemon → UI)

| `BusEvent` field | Meaning |
|---|---|
| `bus_sequence` | uint64, daemon-wide, increasing; the first after a daemon start is the start time in ms × 1,000 |
| `event_type`, `event_class` | as above |
| `subject_id` | run, job, node, conversation, document or plugin id |
| `source` | `daemon`, `node:<node_id>`, `job:<job_id>`, `plugin:<plugin_id>` |
| `emitted_unix_ms` | |
| `payload` | `EventPayload`, the same message as the log's (4.3) |

The daemon keeps the last 10,000 bus events in memory (`daemon.bus_buffer_events`). A client that reconnects with an `after_bus_sequence` still in the buffer gets the gap replayed. Otherwise it gets `RRS-C0401` and refetches state with the `*.list` / `*.get` commands.

### 7.3 Event types

Names are `<area>.<what_happened>` in past tense or noun form. Every event type carries `stability` in its `EventTypeDescriptor` (4.3); all are `preview` until Phase 2. The core event types are one `const` table, `rastai_core::event_types::EVENT_TYPES` (file `rastai-core/src/event_types.rs`; rows of `EventTypeRow`: type, class, emitter, payload message, stability, since version). `rastai-server` serves `ListEventTypes` from it, and codegen writes `schemas/events/<event_type>.json` and the `event_types` list of `schemas/names.json` from it (12.6). Durable events from a node are not logged by the node; they are also carried as state in every `Heartbeat`, so the daemon reconciles by snapshot after a disconnect. `download.finished` is carried as its job's `JobInfo.download_finished` (4.4). The payload messages of the (M1) rows, field by field, are in 4.3; each later milestone's contract PR fixes its own.

| Event type | Class | Emitter | Main payload |
|---|---|---|---|
| `job.state_changed` | durable | node | job_id, from_state, to_state, reason, exit_code, Diagnostic |
| `job.progress` | ephemeral | worker, node | fraction, message; the node sends it for a `doctor_selftest` launch it killed or lost (4.4) |
| `job.log_line` | ephemeral | node | stream (stdout/stderr), text |
| `run.state_changed` | durable | worker, chain driver, daemon | reason, run state (9.5) or eval run state (9.6); the daemon writes, in its own log, only the final state of a run whose job ended without one (9.5) |
| `run.metrics` | durable | worker | step, `values{name: f64}` (names in 15.7) |
| `run.tags_changed` | durable | daemon | run_id, tags |
| `run.imported` (M5) | durable | worker (`data_import`, mode `run_logs`) | source kind, source id, imported run id, config and metrics blob refs |
| `run.deleted` (M5) | durable | daemon | run_id (the archive's tombstone) |
| `chain.step_started` (M5) | durable | daemon chain driver | chain run id, step index and name, child run id |
| `chain.step_finished` (M5) | durable | daemon chain driver | step index, child outcome, gate result |
| `checkpoint.saved` | durable | worker | checkpoint_id, step, folder, file hashes, is_best |
| `checkpoint.resumed` (M5) | durable | worker | step, from checkpoint |
| `train.preempted` (M5) | durable | worker | signal, checkpoint step |
| `artifact.created` | durable | worker, daemon | artifact_id, kind, content_hash, size_bytes, home_node_id, parents[]{id, relation} (one `lineage` row each, 8.2) |
| `lineage.linked` (M5) | durable | daemon | from_id, to_id, relation: a lineage link whose child isn't an artifact (8.2) |
| `pin.changed` | durable | daemon | subject kind and id, pinned |
| `model.state_changed` (M3) | durable | node | model_ref, runtime, state, gpu_indices, lease_id |
| `lease.state_changed` (M3) | durable | node | lease, from, to |
| `node.heartbeat` | ephemeral | node | `NodeTelemetry` (GPU util, VRAM, temps, RAM, disk) |
| `node.state_changed` | durable | daemon | node_id, from_state, to_state |
| `sandbox.state_changed` (M5) | durable | node | sandbox_id, run_id, from, to |
| `transfer.progress` (M9) | ephemeral | node | transfer_id, bytes_done, bytes_total |
| `transfer.finished` (M9) | durable | node | transfer_id, hash, ok, Diagnostic |
| `download.progress` | ephemeral | node | model_ref, bytes_done, bytes_total; the daemon republishes it from the node's `WatchLive` with subject the job id (4.4, M2-19) |
| `download.finished` | durable | node | model_ref, revision, ok, model_hash, size_bytes, Diagnostic (the reason when ok is false; a note on a success), license, gated, fetched_every_file (M2-19). Written by the daemon: the node reports it in `JobInfo.download_finished`; the daemon appends it to `<data>/daemon/events.log` through `record_daemon_event`, subject the job id, at least once per job (a repeat is harmless: the index is idempotent and consumers key on `job_id`), before the job's terminal `job.state_changed`, and indexes an `ok` one into `models` (8.2, 4.4) |
| `hardware.self_test_started` | durable | worker | `SelfTestStarted{gpu_indices, fingerprint}` (4.9): written once by a `doctor_selftest` job, before the first GPU check (4.4) |
| `hardware.gpu_self_test_begun` | durable | worker | `GpuSelfTestBegun{gpu_index}` (4.9): written by a `doctor_selftest` job before its first device call on that GPU; the node's watchdog runs from it (4.4) |
| `hardware.gpu_self_tested` | durable | worker | `rastai.common.v1.SelfTestVerdict` as it is: one GPU's verdict, written by a `doctor_selftest` job when that GPU's checks end (4.4) |
| `egress.active` | ephemeral | daemon, node (from an `EgressReport`) | `EgressActive{purpose, host, subject_id}`; the egress badge reads nothing else. Purposes include `api_adapter`, `hf_download`, `hf_cdn_download` (a Hub file's redirect to its CDN host, which never gets the token), `hf_api` (the daemon's own Hub API requests: whoami for `hf.login`, repository metadata for `hf.license.check` and a download's plan, and the license probe; M2-18), `hf_upload`, `remote_node` (an SSH node's link while it carries data) and `archive` (during sync). |
| `chat.token` (M3) | ephemeral | gateway (daemon) | conversation_id, message_id, token_id, text, logprob |
| `conversation.changed` (M3) | durable | daemon | conversation_id, message_ids added, flags changed |
| `conversation.deleted` (M3) | durable | daemon | conversation_id, node_id, run_ids[], blob_hashes[] (ids and hashes only): a removal that waits for an unreachable node |
| `gateway.request_logged` (M3) | durable | worker (from the node gateway's `GenerateFinished.gateway_log`) | `GatewayRequestLogged` (4.9): content-free; the record itself is a blob the daemon writes into `gateway_log`, then deletes |
| `psychology.packet` (M4) | ephemeral | Inspectable worker via node | `LivePacket` |
| `gym.peek_step` (M7) | ephemeral | worker | sandbox_id, rollout_id, step_index, kind (thought/action/observation), text |
| `gym.rollout_finished` (M7) | durable | worker | rollout_id, group_id, reward, outcome (`done`, `max_turns`, `time_cap`, `sandbox_oom`, `infra_failure`), detached, policy_step, trace blob |
| `gym.group_finished` (M7) | durable | worker | group_id, advantages, partial flag |
| `eval.test_result` (M5) | durable | eval plugin job | test_id, checkpoint ref, passed, score, judge verdict blob |
| `eval.suite_finished` (M5) | durable | eval plugin job | passed, counts, changed tests |
| `dataset.check_finished` (M5) | durable | worker | duplicates, leakage, PII counts, report blob |
| `design.stats_updated` (M6) | ephemeral | daemon | document_id, params, FLOPs/token, memory, fits[] |
| `document.changed` | durable | daemon | document_id, content_hash, undo position |
| `command.finished` | durable | daemon | journal_id, command_id, principal, ok, code |
| `plugin.state_changed` | durable | daemon | plugin_id, from_state, to_state, Diagnostic |
| `diagnostic.reported` | durable | any | Diagnostic, subject_id |
| `archive.status_changed` (M11) | durable | daemon | from, to (`off`, `ok`, `lagging`, `unreachable`, `misconfigured`), Diagnostic |
| `archive.synced` (M11) | durable | daemon | stream, acked position, rows and objects written |
| `archive.progress` (M11) | ephemeral | daemon | stream, items done, items total |
| `archive.pruned` (M11) | durable | daemon | run_ids[], blob hashes freed (so `rebuild-index` restores the stubs) |
| `archive.restored` (M11) | durable | daemon | kind, ids, frames restored, Diagnostic |
| `archive.purged` (M11) | durable | daemon | ids removed from the archive |

---

## 8. Storage

### 8.1 Data directories

`<config>`, `<data>`, `<cache>`, `<state>` and `<runtime>` below are resolved once, in `rastai-core/src/paths.rs` (`resolve_paths`, `DataPaths`). No other code builds paths (§4: no hard-coded paths). `RASTAI_HOME` overrides all of them to subfolders of one directory (tests, portable installs). The Python SDK reads only `RASTAI_DAEMON_SOCKET` and `RASTAI_URL` (no `RASTAI_HOME`, no `XDG_*`).

| Name | Linux (XDG, prototype) | macOS (later) | Windows (later) |
|---|---|---|---|
| `<config>` | `$XDG_CONFIG_HOME/rastai` (`~/.config/rastai`) | `~/Library/Application Support/Rastai/config` | `%APPDATA%\Rastai` |
| `<data>` | `$XDG_DATA_HOME/rastai` (`~/.local/share/rastai`) | `~/Library/Application Support/Rastai` | `%LOCALAPPDATA%\Rastai\data` |
| `<cache>` | `$XDG_CACHE_HOME/rastai` (`~/.cache/rastai`) | `~/Library/Caches/Rastai` | `%LOCALAPPDATA%\Rastai\cache` |
| `<state>` | `$XDG_STATE_HOME/rastai` (`~/.local/state/rastai`) | `~/Library/Logs/Rastai` | `%LOCALAPPDATA%\Rastai\logs` |
| `<runtime>` | `$XDG_RUNTIME_DIR/rastai` (0700); without `XDG_RUNTIME_DIR`, `/tmp/rastai-<uid>` (0700; see below) | `$TMPDIR/rastai-<uid>` | named pipes `\\.\pipe\rastai-<user>-<name>` |

| Path | Holds |
|---|---|
| `<config>/settings.json` | user settings (`rastai.settings/1`), their only store; written atomically (11.1) |
| `<config>/keybindings.json`, `<config>/layouts/` | user keybindings and layouts; written atomically (11.1) |
| `<config>/chat-templates/<model_hash12>.jinja` | the user's chat template override for one model |
| `<config>/desktop-window.json` | the desktop shell's window geometry |
| `<config>/auth/owner.token` | owner token, mode 0600; any other mode, including one group or others can write such as 0620, refuses the daemon start (`RRS-C1008`). Its text is the token: 32 random bytes written as 64 lowercase hex characters, with an optional trailing newline, and nothing else. A missing file is created on the first start and written atomically (11.1): the text goes to `owner.token.tmp` in the same folder, created with mode 0600 when it is opened (never readable by others, not even briefly), then synced and renamed over `owner.token`, so a crash can't leave a partial token; a leftover `owner.token.tmp` is removed on the next start. The `auth` folder needs to be writable only when the token is created. A file that doesn't hold a 64-lowercase-hex token refuses the start (`RRS-C1010`); the daemon never accepts it as a credential or rewrites it |
| `<config>/auth/secrets.enc` | the encrypted secret store used when the OS keychain isn't available (8.5): ChaCha20-Poly1305, mode 0600, written through `secrets.enc.tmp` like `owner.token`; any other mode is refused (`RRS-S4005`) |
| `<config>/auth/secrets.key` | the key of `secrets.enc` (8.5): 32 random bytes as 64 lowercase hex characters, mode 0600, written through `secrets.key.tmp`; any other mode is refused (`RRS-S4005`) |
| `<data>/rastai.db` | index database (WAL) |
| `<data>/vault.db` | conversations and gateway logs |
| `<data>/blobs/` | blob store (8.4) |
| `<data>/runs/<run_id>/` | run folders (8.4) |
| `<data>/daemon/events.log`, `<data>/daemon/events-<n>.log` | the daemon's durable event log and its rolled segments (7.1) |
| `<data>/identity/daemon.key`, `<data>/identity/node.key` | Ed25519 identities (0600) |
| `<data>/node/paired_daemons.json`, `<data>/node/known_nodes.json`, `<data>/node/ssh_known_hosts` | pinned keys (`paired_daemons.json`: `{"format_version": 1, "daemon_ids": [...]}`, mode 0600; a daemon id is its public key, 8.6); OpenSSH known-hosts file with pinned host keys |
| `<data>/node/hardware_profile.json` | the last self-test: the profile detected at node start with its verdicts, and the self-test's job, run, environment and `HardwareFingerprint` (`format_version` 1, mode 0600, written atomically through `hardware_profile.json.tmp` by the node only; shape and staleness in 4.4, keys in 15.8; M2-20) |
| `<data>/node/rastai.previous`, `<data>/node/update-attempt.json`, `<data>/node/rastai-<version>.partial` | (L2) node self-update: the previous binary run by `ExecStartPre`, the unproven-update record (`from_version`, `to_version`, `starts`, `first_start_unix_ms`, `state`); the update download |
| `<data>/envs/<environment_id>-<lock_hash12>/` | uv environments; `.rastai-ready` is written last and marks a complete one (its keys are in 15.8); a folder without it is never used and is deleted by the next ensure. A folder named like one (`<environment_id>-<12 lowercase hex>`) is an environment only when its own marker holds a lock hash whose first 12 hex digits are its name's, whoever lists it (the node's jobs, the daemon's list of this folder); any other name (a developer's `cpu-dev`) is taken as it is (M2-16). From M2-19's part B a uv-shaped folder runs jobs only when its lock is the bundle's current one; an older lock's folder, marked or not, is never used, and a developer-named folder comes next (4.4, "Which folder runs an id's jobs") |
| `<data>/node/environment-syncs/<environment_id>-<lock_hash12>.json` | the running uv sync's process (`format_version`, `pid`, `process_group_id`, `start_ticks`, `boot_id`), written atomically before uv's first output is read and removed when the sync ends; a node killed mid-sync leaves it, and the next ensure of that environment kills the group it names before it deletes the folder, only when the pid is above 1 and still leads its own group, that group isn't the node's own, and the pid's start ticks and boot id still match (the rule `job.json`'s process passes, 9.1). Where `/proc` can't be read (macOS, Windows) no record is written and a uv a killed node left isn't stopped (M2-16) |
| `<data>/python/` | uv-managed CPython 3.12 |
| `<data>/bin/` | the node bundle on a box (`rastai`, `uv`, environment projects, wheels); `rastai-<version>` is the AppImage's daemon copy. The node reads the bundle beside its own executable: `uv`, and the environment projects in `envs/` (`envs/environments.json`, `envs/<environment_id>/pyproject.toml` and `uv.lock`), the layout of `python/envs/` (M2-16) |
| `<data>/plugins/<plugin_id>/<version>/` | unpacked plugin code and `env/` (plugin venv layered on the base env with a `.pth`). Replaceable: an update unpacks into `<version>.installing/`, then renames; GC or uninstall deletes old versions. Holds no user data. |
| `<data>/plugin-data/<plugin_id>/` | the plugin's private files (its own SQLite and caches), kept across versions (rules below). Blind A/B votes are **not** here: they are a project document (5.2). |
| `<data>/engines/llama-server/<build>/` | verified llama-server builds |
| `<data>/projects/` | default location for new projects |
| `<data>/backups/rastai.db.<yyyymmdd>`, `<data>/backups/vault.db.<yyyymmdd>`, `<data>/backups/.incoming/` | (L2) daily `VACUUM INTO` snapshots and their temp folder |
| `<data>/rastai.db.pre-<version>`, `<data>/vault.db.pre-<version>`, `<data>/rastai.db.broken-<unix_ms>`, `<data>/vault.db.damaged-<unix_ms>` | database copies before an update and during a rebuild (each rebuild keeps the old index, byte for byte, as one `rastai.db.broken-<unix_ms>` copy of its own, never a hard link to the live file, with the old file's mode, and so does one killed after it set the old index aside); the damaged vault kept after `storage.vault.recover` (L2) until the user deletes it |
| `<data>/rastai.db.rebuilding` | the index `rastai storage rebuild-index` writes; renamed to `rastai.db` once whole and checked, so a killed rebuild leaves the old index in place (M1-33); the next rebuild removes a leftover one |
| `<data>/rastai.db.salvage` | the scratch copy of the old `rastai.db` (with its `-wal`) that `rastai storage rebuild-index` reads the kept tables from, migrated first if it is older, so the old file itself is never written (M1-33); removed once read, and the next rebuild removes a leftover one |
| `<cache>/torch/`, `<cache>/uv/` | compile and package caches (safe to delete) |
| `<cache>/tokenizers/<model_hash12>/`, `<cache>/tokenizers/plugins/<plugin_id>/<tokenizer_id>/` | tokenizer files for models on other nodes; plugin tokenizer files on every node |
| `<cache>/hf-headers/<org>--<name>/<revision>/<file>.json` | cached safetensors headers |
| `<cache>/uploads/` | private data uploaded to a node |
| `<cache>/updates/` | downloaded update packages |
| `<cache>/commands-<app version>.json` | the CLI's help cache |
| `<hub cache>/.locks/<repo folder>/<etag>.lock` | huggingface_hub's own per-file download lock, shared with HF tools; `<hub cache>` is the Hugging Face hub cache (`hf_cache_dir`), not Rastai's cache, and `rastai_core::paths::hf_lock_path` is the one function that builds the path |
| `<state>/logs/daemon.jsonl`, `<state>/logs/node.jsonl` | structured logs from the in-house JSON-lines logger, rotated |
| `<state>/logs/llama-server/<job_id>.log` | llama-server output |
| `<state>/daemon.session.json` | pid, version, `boot_id` and start time of the running daemon; deleted on a clean stop, so finding one at start means a crash |
| `<state>/crash-reports/crash-<yyyymmdd-hhmmss>.zip`, `<state>/crash-reports/panic-<unix_ms>.json` | local crash reports and the panic hook's output; never uploaded |
| `<runtime>/daemon.sock`, `node.sock`, `node-hub.sock`, `worker-host.sock`, `jobs/<job_id>.sock`, `daemon.lock`, `daemon.port` | sockets, lock and the chosen port |
| `<runtime>/remote/<node_id>/node.sock`; remote `<runtime>/node-hub-<session_id>.sock` | the two SSH-forwarded sockets (fresh per SSH session) |
| `<runtime>/desktop.lock`, `<runtime>/desktop.sock` | the single-instance desktop shell |
| `<install prefix>/share/rastai/plugins/` | preinstalled first-party `.rrsplugin` archives |
| `~/.config/systemd/user/rastai-node.service` | the standalone node's unit: `ExecStartPre=-<data>/node/rastai.previous node check-update` (L2), `Restart=on-failure`, `RestartSec=5`, `KillMode=process` |

**Runtime folder without `XDG_RUNTIME_DIR`** (containers, `su`, some SSH sessions; M1-20, for the owner's review). The sockets go in `/tmp/rastai-<uid>`, as on macOS, not under `<state>`: a Unix socket path holds at most 107 bytes, and `<state>/runtime/remote/<node_id>/node.sock` is 113 bytes already under `/home/snub` (a node id is 57 characters). Under `/tmp/rastai-<uid>` the longest socket path is 97 bytes for any user id, and under `/run/user/<uid>/rastai` 102; a test in `paths.rs` checks both. `bind_local_socket` creates the folder 0700 and refuses one that another user owns or that is group- or world-accessible, so a folder planted in the shared `/tmp` can't catch the sockets. `take_daemon_lock` creates it the same way and refuses, with `RRS-S0007`, a folder that is a symbolic link, another user's or open to group or others, and a `daemon.lock` that is a symbolic link or not a regular file, so a planted link can't make the daemon lock or overwrite another file (M1-23). The user id is the owner of `/proc/self`; only without `/proc`, where it can't be read, `<runtime>` falls back to `<state>/runtime`. With `RASTAI_HOME` the sockets are under `RASTAI_HOME/runtime`, so a portable or test folder needs a short path (24 bytes or fewer keeps every socket within the limit).

**Plugin data** (`<data>/plugin-data/<plugin_id>/`). It holds a plugin's private state, so a routine update must never lose it.
- **One folder per plugin, not per version.** It survives update, downgrade, disable and enable. Only `plugin.uninstall` with `delete_data: true` removes it. `storage.gc` never touches it.
- **The plugin host passes the path.** It creates the folder before the module's first start, and the node sets `RASTAI_PLUGIN_DATA_DIR` when it starts the plugin's module or a job for the plugin (`JobSpec.plugin_id`). The plugin writes its private files nowhere else.
- **(L2) Newer data, older code.** The host keeps `plugin-data.json` in the folder with `last_version`, the highest plugin version that opened it read-write. When the installed version is older (a downgrade), the node also sets `RASTAI_PLUGIN_DATA_READ_ONLY=1`, and the host reports `RRS-P3005` with the fix "update the plugin".
- **`system.bundle` excludes** `<data>/plugin-data/`: user data never goes into a support bundle. It reads only the files 6.7's allowlist names.
- **kill -9:** the crash matrix kills a plugin update mid-unpack and checks that `plugin-data/<plugin_id>/` is byte-identical afterwards.

**Hugging Face cache:** read in place from `$HF_HUB_CACHE`, else `$HF_HOME/hub`, else `~/.cache/huggingface/hub` (spike `hf_cache.py`; `hf_cache_dir` in `rastai-core`). Downloads write the standard layout (`models--<org>--<name>/blobs`, `snapshots/<revision>`, `refs/`) so other HF tools see them. Weights are never copied (§19). `HF_HUB_OFFLINE=1` is honored.

### 8.2 `rastai.db` (SQLite, WAL, one writer thread)

Every table and every column is listed here and in 8.3, because `check-names` compares these two tables with the migrated databases (12.6).

| Table | Columns |
|---|---|
| `schema_migrations` | `version`, `applied_unix_ms` |
| `projects` | `project_id`, `path`, `name`, `opened_unix_ms` (no `data_policy`: a project's policy is a setting, read from its `settings.json`, 11.1) |
| `documents` | `document_id`, `type`, `path`, `project_id`, `content_hash`, `updated_unix_ms` |
| `undo_steps` | `document_id`, `position`, `forward_patch_json`, `inverse_patch_json`, `journal_id` |
| `command_journal` | `journal_id`, `command_id`, `principal`, `arguments_json` (`secret` and `content` fields redacted, 5.1), `ok`, `code`, `idempotency_key`, `result_json` (`secret` and `content` fields of the result redacted, 5.1; an idempotent replay returns it as stored), `job_id`, `started_unix_ms`, `finished_unix_ms`, `arguments_hash` (what the idempotency check compares: BLAKE3 of the canonical, unredacted arguments, keyed with the owner token's hash, which never reaches disk; written only for a row with an idempotency key, NULL otherwise, 5.1) |
| `tokens` | `token_id`, `name`, `token_hash` (BLAKE3), `scopes`, `created_unix_ms`, `revoked_unix_ms`, `created_by` (the principal that ran `token.create`, written as `command_journal.principal` writes it, 6.3: `owner`, `token:<token_id>` or `plugin:<plugin_id>`; empty text when nothing recorded it; added by migration `0003`, see "Token creators and revocation" below) |
| `nodes` | `node_id`, `name`, `transport` (local/ssh), `address`, `state`, `protocol_version`, `capabilities`, `last_heartbeat_unix_ms` |
| `runs` | `run_id`, `kind`, `state`, `project_id`, `node_id`, `parent_run_id`, `record_hash`, `acked_sequence`, `created_unix_ms`, `finished_unix_ms`, `pinned`, `archive_state` (`local`, `archived`, `pruned`; 9.9) |
| `run_metrics` | `run_id`, `sequence`, `step`, `name`, `value`, `emitted_unix_ms` |
| `run_tags` | `run_id`, `tag` |
| `jobs` | `job_id`, `run_id`, `node_id`, `kind`, `state`, `pid`, `process_group_id`, `exit_code`, `error_code` |
| `checkpoints` | `checkpoint_id`, `run_id`, `step`, `folder`, `node_id`, `is_best`, `pinned` |
| `artifacts` | `artifact_id`, `kind` (15.7), `content_hash`, `size_bytes`, `home_node_id`, `pinned`, `created_unix_ms` |
| `artifact_copies` | `artifact_id`, `node_id`, `path`, `verified_unix_ms` |
| `lineage` | `from_id`, `to_id`, `relation` (the list below) |
| `models` | `model_ref`, `model_hash`, `family`, `license`, `gated`, `twin_of`, `twin_same_weights`, `format_info_json` (GGUF or safetensors header facts), `size_bytes` |
| `plugins` | `plugin_id`, `version`, `state`, `content_hash`, `granted_permissions`, `source` |
| `transfers` | `transfer_id`, `node_id`, `direction`, `path`, `hash`, `bytes_done`, `bytes_total`, `state` |
| `log_cursors` | `log_name`, `acked_sequence`: the daemon log's ack, like `runs.acked_sequence` |
| `plugin_event_deliveries` | `plugin_id`, `handler_id`, `command_id`, `event_type`, `log_name`, `sequence`, `run_id`, `subject_id`, `queued_unix_ms`, `delivered_unix_ms`, `journal_id`, `code`; key `plugin_id`, `handler_id`, `log_name`, `sequence`. M5 builds only what Evaluation auto-run and pins need (queue, deliver once, retry on restart); backlog views, per-plugin limits and redelivery tools are L2 work. |
| `archive_cursors` (M11) | `stream` (`log:<log_name>`, `run_log:<run_id>`, `table:<name>`, `vault_changes`, `blobs`), `position`, `acked_unix_ms`. Written only after the MySQL commit for that position. |

**Token creators and revocation (SEC-01, threat model R28).** A token or plugin holding `system.admin` can run `token.create` (6.3, 6.4), so a leaked one could make a successor before the owner revokes it. `tokens.created_by` records who made each token, so revocation follows what a principal made:
- **Recording.** `token.create` writes its caller's principal (`principal_label`, the same text as `command_journal.principal`) to the new row's `created_by`: `owner`, `token:<token_id>`, or `plugin:<plugin_id>` (a plugin's module or job, or the owner narrowed by `acting_plugin_id`, 4.2). A dry run writes nothing.
- **Only the owner narrows.** `execute_command` refuses a non-empty `acting_plugin_id` from every principal but the owner (the owner's session, `owner.token` or the `daemon.sock` peer) with `RRS-C1005`, its scope shown as `owner`, as the first of its checks (4.2, flows/platform.md 3.2). So `created_by` is always the authenticated caller unless that caller is the owner: a token's `token.create` is recorded as `token:<token_id>`, never as a plugin it names, and a plugin can't act as another plugin. Otherwise a leaked `system.admin` token could narrow to an enabled plugin granted `system.admin` and make a successor recorded as `plugin:<plugin_id>`, which revoking the token wouldn't reach. The owner narrowed by a plugin UI is recorded as that plugin, so disabling the plugin sweeps what its UI made; the owner can't be revoked anyway.
- **Revoking cascades.** `token.revoke` revokes, in the same write transaction, the named token and every live token whose `created_by` chain leads to it: the tokens it made, the tokens those made, and so on. Every token in the cascade gets the same `revoked_unix_ms`. Once the transaction commits, each one is marked revoked in the gate's cache, so its next request is refused with `RRS-C1006`, and its open streams close (flows/platform.md 4.3). Revoking a token that is already revoked keeps its own first time and still revokes the live tokens under it. `TokenRevokeResult` names only the token asked for; `token.list` with `include_revoked` shows the rest.
- **Disabling a plugin cascades.** When a plugin becomes `disabled` (`disable_plugin`, which `plugin.disable` (M8) calls) or `uninstalled` (M8), every live token whose chain leads to `plugin:<plugin_id>` is revoked the same way. For a plugin with a `plugins` row (installed or preinstalled), the cascade commits in the same write transaction that saves the row's new `state`, so neither a create nor a crash can fall between the two. A dev plugin (a folder in `plugins.dev_paths`, 11.1) has no row, so its cascade is a write transaction of its own. A plugin the host moves to `incompatible` or `failed` (9.7) keeps its tokens: that isn't the owner's decision and may undo itself, and while the plugin isn't enabled its own principal holds no scope (6.3).
- **No gap for a racing create.** `token.create` writes its row only while its creator is still live, and how that is checked depends on the creator:
  - a `token:` creator is checked in the writer transaction that inserts the row: the insert and every cascade go through the one writer thread (8.2's title), so if the creator is revoked the create is refused with `RRS-C1006`. A row that is already revoked when it is inserted (a rebuild copies such rows) admits no one and isn't checked;
  - a `plugin:` creator is checked against the plugin host's own state, which a dev plugin has and a `plugins` row may not yet show. The plugin host keeps one lock for this. `token.create` for a `plugin:` creator holds it from its check that the plugin is `enabled` until its insert has committed; disabling or uninstalling a plugin holds it from the state change until its cascade has committed and its tokens are marked in the cache. A create that finds the plugin no longer `enabled` is refused with `RRS-C1005` (its grant is empty, 6.3).

  Either way, a create's insert lands before a cascade that then sweeps it, or after the creator's revoke and is refused, so no token is made after its creator's revoke has swept.
- **The gate's cache follows the database.** `token.create` adds its new token to the gate's cache before it sends its insert, and removes it again if the insert fails or is refused. Nobody holds the token's text until the create answers, so the early entry admits no one. A cascade marks its tokens only after its transaction commits, so a swept token's entry is always there to mark, and no create can put a live entry back afterwards. The token `token.revoke` names is marked at once, with no read; the rest of a cascade is read back from `tokens`. If that read fails, the daemon can't tell which tokens the cascade swept, so it marks every scoped token revoked and logs why: the gate fails closed until the next start loads the cache from `rastai.db` again. The revoke itself has committed, so `token.revoke` still answers with its result. A token missing from the cache gets the gate's generic credential refusal; only a cached token marked revoked gets `RRS-C1006`.
- **Starting the daemon sweeps plugins that are gone.** After the plugins load and before the HTTP listener opens (flows/platform.md 2.1), the daemon revokes every live token whose chain leads to a `plugin:<plugin_id>` the plugin host holds no plugin for, or holds as `disabled`, and marks them in the cache. This is what dropping a dev path does to that plugin's tokens: `plugins.dev_paths` is owner-only (11.1) and read at start, so its plugin is gone at the next start and its tokens with it. A row that says `uninstalled` and a plugin folder removed by hand are swept the same way, and so is a disable whose cascade a crash cut short. A dev folder whose manifest no longer reads is held under its folder's name (9.7's `failed`), so its old id's tokens are swept when that id differs from the folder's name, and kept, like any `failed` plugin's, when it is the same.
- **A chain stops at the owner.** The owner is never revoked, so a token the owner made is revoked only when it is named itself; a chain is followed only through `token:` and `plugin:` creators.
- **Not covered in M1: a plugin installed by a token.** A token holding `plugins.manage` could, from M8, install a plugin granted `system.admin`; that plugin's tokens chain to `plugin:<plugin_id>`, not to the token, so revoking the token doesn't reach them. The M8 install pipeline (M8-E02, #136) decides how an install records who asked for it.
- **Not covered in M1: a token running a plugin's command.** From M4 a plugin's commands run in its module as `plugin:<plugin_id>`. A token that runs a command of a plugin granted `system.admin`, where that command calls `token.create`, makes a token that chains to `plugin:<plugin_id>`, not to the token, so revoking the token doesn't reach it; disabling the plugin does. The M4 module host decides whether a call a plugin makes on a caller's behalf records that caller.
- **Migration `0003`** (`crates/rastai-store/src/index/migrations/0003_token_creator.sql`) is plain SQL, like the migrations before it. Its test is `migration_0003_fills_created_by_from_the_journal_and_revokes_orphaned_successors` at the bottom of `crates/rastai-store/src/store.rs`, because a file at version 2 is made with the crate-private migration functions; `crates/rastai-store/tests/index_migrations.rs` checks the new column and the version. It adds `created_by TEXT NOT NULL DEFAULT ''` to `tokens`. It fills each existing row from the command journal with `json_extract`: the `principal` of the successful `token.create` row whose `result_json` names that `token_id` (the id isn't `secret`, so the journal keeps it), and leaves the empty text where no row names it. A `plugin:<plugin_id>` principal is taken at face value: before SEC-01 any caller could narrow, so a row made by a token narrowed to that plugin reads the same as one made by the owner narrowed by the plugin's UI, and the journal keeps nothing that tells them apart. Such a token chains to the plugin, not to the narrowing token (threat model R28 names this residual). In the same migration, a recursive common table expression finds every live token whose filled-in chain leads to a token already revoked, or to a plugin whose `plugins.state` is `disabled` or `uninstalled`, and revokes it at the migration's time, so a successor made before this rule doesn't outlive its creator. The gate's cache is loaded after migrations run, so it sees these revokes.
- **Rebuild.** `tokens` is copied from the old file (the rebuild rule below), `created_by` with it.

**Job rows without a run row** (M2-19). Indexing a `job.state_changed` record updates the job's existing `jobs` row whatever its run (`state`, `exit_code`, and `error_code` from the record's diagnostic, `''` when it has none), and inserts a row only when the record's run has a `runs` row (a rebuild, which gets `''` for `node_id` and `kind`). The rows of a `download` job and of a `daemon_task` job have no `runs` row: the daemon writes each with its node and kind when it creates the job (`submit_job` for a download, `queued`; the starting command for a `daemon_task`, 4.4), and records then only move it. A rebuild (new code in part A) restores a download's row from its run folder: for a folder with no `run.json`, it reads `runs/<run_id>/job_spec.json` (at most 1 MiB, parsed strictly by `job_spec_from_json`) and inserts the job it names `queued`, with `kind` `download` and the embedded node's id, before the daemon log is replayed, so the log's records then move it to the state it reached and a download still running on a node keeps its row (the next full `ListJobs` moves it on). A file that can't be read is passed over with `RRS-S0006` in the rebuild's report, and one whose spec doesn't fit (not `kind` `download`, a `run_id` that isn't its folder's, an empty or malformed `job_id`) with `RRS-E2006`; neither fails the rebuild. Only the run's current job comes back (the one the file names), so the earlier tries of a resubmitted download don't, and the run's job count restarts there. A `daemon_task` row isn't restored: it has no folder, and a live one would be failed at start anyway (4.4). `models` is rebuilt from `download.finished` either way. If daemon-log segments are ever expired (`storage.gc`'s expired logs, M5), a rebuild re-queues the downloads whose final records were pruned; they fetch nothing, since their files are in the cache, and only hash again. Today's `UPSERT_JOB_STATE` (`crates/rastai-store/src/index/runs.rs`) is an `INSERT … SELECT … WHERE EXISTS (runs row) ON CONFLICT DO UPDATE`, which moves no row whose run has no `runs` row; splitting it into an update of an existing row and the guarded insert is code part A's first item.

**`models` rows from downloads** (M2-19). In M2 the only writer of `models` is the index of `download.finished` records (7.3), so the table is rebuilt from the daemon log like any index. A job's record can be appended more than once (at least once, 4.4), so every write here is idempotent: indexing the same record again leaves the row as it was. A record with `ok: true` whose fields passed the daemon's checks (4.4) upserts the row whose `model_ref` is `hf:<repository>@<revision>` (the commit, so one row per snapshot; the repository in the case the job asked for): `license`, `gated` and `size_bytes` from the record, and `model_hash` by one rule, since a commit has one model hash: an empty hash never replaces a stored one, a hash fills an empty one, and a non-empty hash that differs from the stored non-empty one replaces it only when the record's `fetched_every_file` is true (every byte of that download came from the Hub in that job, so it is the better witness), and otherwise leaves the stored one. The daemon compares the payload's hash with the row when it checks the payload (4.4), and when the stored one stays it records a `diagnostic.reported` with the warning `RRS-M2010` (`subject_id` the job) before the `download.finished` record; the index itself writes no record, so a rebuild adds none, and a rebuild that replays both records in order reaches the same hash. **The way out of a wrong stored hash** is the warning's fix: delete the repository's folder from the Hugging Face cache and run `model.download` of that commit again; with nothing in the cache the job fetches every file from its first byte, its record has `fetched_every_file` true, and its hash replaces the stored one. No new command is needed, and nothing else ever replaces a stored hash. `family`, `twin_of`, `twin_same_weights` and `format_info_json` are left as they are (a new row gets `''`, `''`, 0 and `'{}'`): `model.inspect` reads the family each time and writes nothing, and the twin is M3's `model.twin.set`. A record with `ok: false` (failed, cancelled, or a hash a signal stopped) writes and removes nothing. `model.list` reads the rows by `model_ref` (6.6).

**There is no `settings` table.** Settings, keybindings and layouts live only in the files of 11.1; `rastai.db` keeps no copy (spec v5.4 §19). Platform flow §8.4 and any other doc must not name a settings table.

**Rebuild rule:** `rastai storage rebuild-index` (CLI-only, offline) rebuilds every table from the event logs (run logs and the daemon log), run records, project folders, the HF cache and the blob store, except:
- `tokens`, `nodes`, `plugins`, `projects`: copied from the old file when it is readable;
- `undo_steps`, `transfers`, `plugin_event_deliveries` and `archive_cursors`: start empty. An empty `archive_cursors` makes the next sync re-send from the start, which is safe because every archive write is an idempotent upsert.

**Pruned runs after a rebuild.** The offline rebuild never talks to the archive: the store never imports it (2.4 rule 7) and only the daemon holds archive credentials (8.5). It recreates pruned runs as stubs from their `archive.pruned` records. When an archive is configured, the daemon fills each stub with every index row but `run_metrics` from the archive at its next start, before the first sync (ADR-0035, amending ADR-0002 decision 7).

**Lineage.** `from_id` is the input and `to_id` is what was made from it, so arrows read in the §26 order: replay → pair → dataset → run → checkpoint → diff.

| Relation | `from_id` → `to_id` |
|---|---|
| `branch_of` | the message a branch rewound from → the branch message |
| `pair_from` | a chosen or rejected message → the dataset that holds the pair |
| `dataset_of` | a conversation → the dataset built from it |
| `trained_on` | a dataset or base model → the run |
| `checkpoint_of` | a run → its checkpoint |
| `diff_of` | a checkpoint → its model diff |
| `replay_of` | a conversation → its replay or replay summary |
| `analysis_of` | a model or conversation → an analysis artifact (projection, probe, attribution graph, tensor fetch, ...) |
| `evaluated_by` | a checkpoint or model → its eval result or eval run |
| `exported_as` | a checkpoint or design → an exported file (GGUF, safetensors, ONNX, eject) |

Every row comes from a durable event, so `rebuild-index` restores all of them:
- **The child is an artifact:** one row per entry of `artifact.created.parents[]`, with `from_id` = the parent's `id` and `to_id` = `artifact_id`.
- **`checkpoint_of`:** from `checkpoint.saved` (the record's `run_id` → the checkpoint).
- **Any other child** (a branch message, a dataset document, a run the daemon creates): the daemon appends `lineage.linked` to its own event log, then indexes it, like any daemon-made durable record.
- `conversation.delete` finds derived data through `replay_of` and `analysis_of`.

### 8.3 `vault.db` (SQLite, WAL, one writer thread; SQLCipher in Phase 2 with the same schema)

| Table | Columns |
|---|---|
| `schema_migrations` (M3) | `version`, `applied_unix_ms` (the vault's own migrations) |
| `conversations` (M3) | `conversation_id`, `project_id`, `title`, `model_ref`, `archived`, `starred`, `pinned`, `settings_json` (current sampling, runtime, lens and interventions), `created_unix_ms`, `updated_unix_ms` |
| `messages` (M3) | `message_id`, `conversation_id`, `parent_id`, `role`, `parts_json`, `token_ids` (blob, little-endian u32; for assistant rows the full context, prompt then generated), `model_hash`, `chat_template_hash`, `settings_json` (`prompt_token_count`, `rewind_from{message_id, token_index}`, `lens`, `interventions`, `interventions_changed_mid_answer`, `runtime`, `engine`), `fidelity`, `finish_reason`, `created_unix_ms` |
| `annotations` (M3) | `annotation_id`, `message_id`, `kind`, `body_json` |
| `gateway_log` (M3) | `request_id`, `conversation_id`, `run_id`, `principal`, `adapter`, `model_ref`, `model_hash`, `runtime`, `prompt_ids`, `generated_ids`, `logprobs` (blob), `sampling_json` (with `template_source`, `engine_build`), `text` (API adapters), `finish_reason`, `stop_kind`, `started_unix_ms`, `finished_unix_ms` |
| `vault_changes` (M3) | `change_id` (increasing), `table_name`, `row_id`, `op` (`upsert`/`delete`), `project_id`, `changed_unix_ms`. The archive outbox, created by vault migration `0001` (M3-E02 builds it; the archiver that reads it is M11), written in the same transaction as the row it describes. `upsert` rows are written only while `archive.enabled` is true. `delete` rows are written whenever an archive connection has ever been configured (`archive.connection` set), even while `archive.enabled` is false, and are sent on the next enabled pass; only an explicit archive removal (forgetting the connection) stops delete recording. Rows of projects without `archive.include_conversations` are dropped by the archiver, except `delete`, which is always sent. Retention (`gateway.retention_days`) is housekeeping, not user intent: it writes no outbox row, so archived `gateway_log` rows stay until `archive.purge`. User deletes (`conversation.delete`) always write a `delete` row. |

- **Finish reasons** (the gateway's `FinishReason`): `stop`, `length`, `cancelled`, `client_disconnected`, `error`, `evicted`.
- Incognito conversations never reach any table. Retention deletes `gateway_log` rows by age (`gateway.retention_days`).
- **One transaction per reply:** the assistant row and its `gateway_log` row are written together after generation. After a daemon kill mid-stream the user row survives and the half-streamed reply doesn't; the serve worker is reattached and Regenerate works (plan §10 row 23).

### 8.4 Blob store, runs and checkpoints

```
<data>/blobs/
  ab/abcdef…(64 hex)          one file per blob, named by its BLAKE3 hash
  .incoming/<random>          writes land here, fsync, then rename into place
  .incoming/<hash>.partial    resumable partial files of transfers
  .quarantine/                blobs that failed their hash check (RRS-S1001)
<data>/runs/<run_id>/
  run.json                    run record (rastai.run_record/1)
  job_spec.json               the JobSpec of a job with no run.json (a download; 4.4, M2-19)
  job.json                    live job info for reattach (fields below)
  events.log                  durable event log (section 7.1)
  events.log.reserve          1 MiB the worker frees on a full disk
  distributed.store           the torch.distributed FileStore for multi-GPU runs
  stdout.log  stderr.log      files, not pipes: a dead node sends no SIGPIPE
  checkpoints/
    step-00001200/            one folder per checkpoint
      weights.safetensors     full weights, or adapter.safetensors for LoRA/frozen-base runs
      optimizer.safetensors   optimizer state as tensors
      rng.safetensors         torch CPU and per-device CUDA RNG states (byte tensors)
      resume.json             rastai.resume/1
    step-00001200.partial/    in-progress write; renamed when complete
  outputs/                    files a job produced before they are registered as artifacts
```

- **`job.json` fields** (written by the node): the node's own `job_id`, `run_id`, `kind`, `state` and `started_unix_ms` (node layout 7.4), then `job_spec`, `job_socket_path`, `worker_host_socket_path`, `run_folder`, `cache_folder`, `environment_id`, `environment_lock_hash`, `hardware_profile`, `granted_leases[]`, `resolved_models{}`, `plugins[]`, `resume_from` (non-empty when the job continues an existing run, which then resumes from its newest complete checkpoint that loads, training-evaluation flow 5.2; a marker, not a checkpoint choice, until `train.resume` defines one, M5), `pid`, `process_group_id`, `process_start_ticks`, `boot_id`, `job_token_hash` (BLAKE3 of the job token, 4.5; the token itself is never on disk), `final_state` (empty while the job is live, then its terminal state as `job_state_name` writes it: `succeeded`, `failed` or `cancelled`); for `download` jobs, once final, also `last_error` and `download_finished` (protobuf JSON of the `Diagnostic` and the `DownloadFinished`, absent when unset), which a restarted node lists (4.4, M2-19); for `doctor_selftest` jobs, `job_spec.gpu_indices` is the list the node filled, and `pid`, `process_group_id`, `process_start_ticks`, `boot_id` and `job_token_hash` name the current launch, rewritten for each launch (4.4, node layout 7.4); such a job saves neither `last_error` nor `download_finished`, and a restarted node doesn't list one that is final, as for `train` (its outcome is in the run's log and `hardware_profile.json`); for `serve_fast` jobs also the llama-server port and `--api-key` (file mode 0600). Start ticks, process group and boot id together guard against PID reuse.
- **`granted_leases[]` and how the worker applies them** (M2-20; `vram.py`). Each entry is `{"gpu_index": <physical index, integer>, "vram_bytes": <integer>, "lease_class": "evictable" | "pinned"}`, one per GPU of the job that holds a granted lease (9.4); the node writes them, the worker only reads them. Before the job's entry runs, `apply_vram_lease` maps each entry to its visible device (the entry's position in the job's sorted `gpu_indices`, the order `CUDA_VISIBLE_DEVICES` gives) and calls `torch.cuda.set_per_process_memory_fraction(min(1.0, vram_bytes / total_memory), device)`, `total_memory` from that device's properties. That caps what PyTorch's caching allocator may hold on the device; it doesn't cap the CUDA context, cuBLAS workspaces or memory another library allocates outside the allocator, which is what the node's over-lease check (`RRS-H3005`) watches. An empty list does nothing: the job has no lease, which is every M2 job and every CPU job. An entry that names a GPU outside `gpu_indices`, a GPU twice, `vram_bytes` 0 or a `lease_class` other than the two words is a bad launch (`RRS-J2001`, exit 2). When the fraction can't be set (torch has no CUDA or HIP device, or the call raises), the worker stops before its first GPU allocation with `RRS-H3008` (exit 1): a job that ran without its limit could push another lease's holder out of memory, so it fails closed. A lease resized during the job comes through the host (`WorkerHostService`, M3) and is applied the same way.
- A checkpoint becomes visible only by the rename from `.partial`. `checkpoint.saved` is emitted after the rename.
- Checkpoint policy default: keep the last 3 plus the best plus any pinned. GC deletes the rest.
- Pinning or exporting a checkpoint registers each file as a blob (hard link when on the same filesystem).
- Remote runs keep their folders on the node. LoRA adapters always sync back; full checkpoints are fetched on demand (§22).
- A project import unpacks into `<target>.importing/` and renames when complete.

### 8.5 Secrets

OS keychain (through `keyring`, `rastai-server/src/keychain.rs`, once follow-up #322 wires it in), service `rastai`, accounts:

| Account | Holds |
|---|---|
| `hf_token` | the Hugging Face token |
| `adapter.<adapter_name>.api_key` | a third-party API key |
| `provider.<plugin_id>.<name>` | a provider plugin's credential (Phase 3) |
| `archive.mysql` (M11) | the password of this daemon's own MySQL user for the archive |
| `archive.objects` (M11) | the S3-compatible access key and secret for the archive blob target (later) |
| `mysql.<connection_name>` | the password of a MySQL dataset source (`MysqlConnection.password_secret`) |

Secrets never enter `.rrsproj`, logs, events, the journal or the archive. Nodes get short-lived values through `NodeHubService.GetSecret`, never archive credentials.

**Two stores, read through** (owner decisions of 2026-10-15 and 2026-12-17 on issue #74; the kernel-keyring step of earlier drafts is dropped). The OS keychain comes first, then the encrypted file `<config>/auth/secrets.enc`, under the same account names. **The OS keychain is not wired in yet:** `keyring`'s Linux store fails `just deny` (2026-12-17), so M2-18 ships with the file only, and wiring the keychain in is follow-up #322. The rules below are still the contract: `rastai-server` builds them behind a small keychain interface, tests them against a fake keychain, and the production keychain answers "unavailable" until #322. In that shipped state every secret lives in `secrets.enc`, each write that lands in the file carries `RRS-S4001` once on its result, and none of the keychain codes (`RRS-S4002`, `S4003`, `S4004`, `S4008`) can be raised.

The keychain answers one of four ways: a value or "absent"; a refusal (locked, access denied); not answering (a keychain service that exists but fails); or unavailable (no keychain in this build or on this machine, so the file is the only store and "absent" there means absent).

- **Lookups read through:** the keychain first, then `secrets.enc`, so a secret saved while the keychain wasn't answering (a daemon started over SSH, say) is still found later. A keychain that refuses the read is `RRS-S4002`, and the lookup doesn't fall through to the file, which may hold an older copy. A keychain that isn't answering falls through to the file. When the file doesn't hold the name either, a caller that can go on without the secret (the HF token for a public model) treats it as absent; only a caller that needs the value gets `RRS-S4004`, whose text also says the secret may never have been saved. With the keychain unavailable, a name the file lacks is simply absent, and the caller's own "missing" answer applies (`RRS-N3007` for `hf_token`).
- **Optional and needed callers.** A missing `secrets.enc` is an empty store, with or without `secrets.key` beside it (a crash between writing the key and the first `secrets.enc` leaves the key alone, and the next write uses it); only a missing key beside an existing `secrets.enc` is `RRS-S4006`. An *optional* caller goes on without the secret: `NodeHubService.GetSecret` (`hf_download`, the download job's token, 4.9) and the Hub metadata request of a download's plan. A *needed* caller can't: `hf.license.check` (it needs the token for a gated repository only, and checks the license with it; no token there is `RRS-N3007`, and an ungated repository is answered without one), adapter and archive credentials, and `secret.list`, `secret.delete` and every write. When the file is refused (`RRS-S4005`) or unreadable (`RRS-S4006`), a needed caller fails with that code, and an optional one goes on without the secret. The two codes are errors, so an optional caller never puts them in `CommandOutput.warnings` (which takes warnings and info, 4.2); where each one reports the code instead (M2-19): the download job puts `GetSecret`'s diagnostic on `download.finished` as its note (4.4), and the plan's Hub request keeps it and, when the Hub then answers 401 or 404 without the token, fails the command with that code instead of `RRS-N3007` or `RRS-N3004` (6.6 step 4); a plan the Hub answered without the token says nothing of it. So a damaged or too-open file never blocks a public download; a gated one is stopped by the license check, which `model.download` runs as a needed caller before it submits the job (6.6 step 7, flows/platform.md 1.4).
- **Writes** go to the keychain when it answers, and a write that lands there also removes the name from `secrets.enc`, so one store holds each name where it can. When the keychain is unavailable or isn't answering, the write goes to `secrets.enc`, and each write that lands in the file carries `RRS-S4001` once on its result (the warning is not limited to the first write after a start, so the user always learns where the secret went). A keychain that refuses a write keeps `RRS-S3005`.
- **`secret.delete`** removes the name from both stores. A keychain that refuses is `RRS-S4003`, and nothing is removed. A keychain that isn't answering leaves the keychain unchecked: the delete removes the file's copy (`removed` says whether there was one) and succeeds with the warning `RRS-S4008`, since a copy in the keychain is left as it is.
- **`secret.list`** returns one `SecretSummary` per name and store (`keychain` or `encrypted_file`, 6.5), sorted by name, never a value; a name both stores hold has a row for each, the keychain's first. With the keychain unavailable it lists the file's rows; with the keychain not answering it lists the file's rows with the warning `RRS-S4008`; a keychain that refuses is `RRS-S4002`. A file that is `RRS-S4005` or `RRS-S4006` fails the list with that code rather than showing a partial list.
- **Left to #322** (14, row 26): which copy wins when both stores still hold a name (the keychain's copy comes first today, so a token rotated while the keychain wasn't answering reverts once it answers again), how the keychain's names are enumerated for `secret.list` (`keyring` has no list call), and moving the file's secrets into the keychain once it is wired in.
- **`{reason}` never carries a secret.** For `RRS-S4001`, `S4002`, `S4003` and `S4006` it is one fixed category word, never an error's Debug output, a keychain error's text or a parser message (a keychain error can hold the secret's bytes, and a JSON error after decrypt can quote a value): `not_wired_in`, `no_service` or `not_answering` (`S4001`); `locked`, `access_denied` or `platform_error` (`S4002`, `S4003`); `io_error`, `key_missing`, `damaged` or `authentication_failed` (`S4006`). The words are stable identifiers, shown in the message as they are so a user can search for them; they are never translated or reworded. `RRS-S4004` and `S4008` have no `{reason}`: their one cause is the keychain not answering, which the title already says. `{name}`, `{path}` and `{command_id}` are account names, file paths and command ids, never values.

**`secrets.enc`** is sealed with ring's ChaCha20-Poly1305 AEAD (`CHACHA20_POLY1305`), called directly from one wrapper file, `rastai-server/src/secrets_file.rs`; ChaCha20-Poly1305 is constant-time in software, so it is safe on a CPU without AES instructions, where AES-GCM is not. Its key is the 0600 file `<config>/auth/secrets.key`: 32 bytes from the operating system's random source, written as 64 lowercase hex characters. The file holds a 12-byte nonce, drawn from the operating system's random source on every write, then the sealed JSON object `{"format_version": 1, "secrets": {<account>: <value>}}` and its 16-byte tag.

- **Writing.** Writes are serialized: one at a time reads the file, changes it and writes it back. Each file is written to `<name>.tmp` in the same folder: a leftover `.tmp` is removed first, then the file is opened with create-new (so a planted file or link is refused) and mode 0600 at open, written, synced and renamed over the file, as `owner.token` is (8.1). `secrets.key` is written and synced before the first `secrets.enc`, so a crash between the two never leaves a file without its key. A write while either file is refused (`RRS-S4005`) or unreadable (`RRS-S4006`) is refused with that code and never written over the file. `secret.set` (and `hf.login`'s store) refuses, before anything is stored, a value over 64 KiB and a name that is empty, over 128 bytes or holds a control character (`RRS-C0002`; 8.5's account forms give no other character set), and a write whose sealed `secrets.enc` would pass the 16 MiB a read accepts is refused with `RRS-S3005`, so no write leaves a file every later read refuses. A write that fails is a write failure, `RRS-S3002` for a full disk and `RRS-S3005` otherwise, never `RRS-S4006`, whose fix moves the store aside; a folder sync that fails after the rename is logged, and the write, which landed, succeeds.
- **Refusals.** Either file with any mode other than 0600 is refused before it is read or written (`RRS-S4005`); one that can't be read, isn't a regular file (a FIFO would block the read), is damaged, or fails authentication on decrypt is `RRS-S4006`, and a missing key beside an existing `secrets.enc` is `RRS-S4006` too, never a new key over the old file. The daemon still starts; only the secrets in the file are unavailable.
- **What it protects.** The key sits beside the data, so against other users the protection is the two files' mode, and against the same user there is none (threat model assumption 1, R25). The encryption itself helps only when `secrets.enc` leaves the machine without `secrets.key` (a backup of one file, say); `system.bundle` never reads `<config>/auth/` (flows/platform.md 1.6).

### 8.6 Ids and hashes

| Thing | Format | Example |
|---|---|---|
| Generated ids | `<prefix>_<26 Crockford base32>` (48-bit ms time + 80 random bits; sorts by time) | `run_01JA2B3C4D5E6F7G8H9J0K1M2N` |
| Prefixes | `run`, `job`, `ckpt`, `art`, `conv`, `msg`, `req`, `lease`, `sbx`, `xfer`, `prj`, `doc`, `jrn`, `tok`, `ses` (generation session), `ro` (rollout), `grp` (group) | |
| Node id | `node_<base32 of the Ed25519 public key>` | |
| Archive source id | `daemon_<base32 of the daemon's Ed25519 public key>` (from `daemon.key`); on every archive row | |
| Hash | `blake3:<64 lowercase hex>` | |
| Model ref | `hf:<org>/<name>@<revision>`, `ckpt:<checkpoint_id>`, `blob:<hash>`, `design:<document_id>`, `api:<adapter>/<model>`, `job:<job_id>` (a policy served live by an RL or gym job, reachable through the gateway) | `hf:google/gemma-3-1b-it@main` |
| Model hash | BLAKE3 over the model's tensors, one line each, sorted by name (UTF-8 byte order), every line `<name> <dtype> <shape> <data hash>` followed by `\n`. `<name>` is the tensor's name as a JSON string literal: RFC 8259 escapes only, `\"`, `\\`, `\n`, `\r`, `\t`, `\b`, `\f`, and `\u00XX` for each other character from U+0000 to U+001F in lowercase hex (`\u001f`); every other character, DEL (U+007F) and non-ASCII included, is written as its UTF-8 bytes, unescaped. `<dtype>` is the safetensors dtype name as the header writes it (`F32`, `BF16`). `<shape>` is the dimensions as compact JSON (`[2,3]`, `[]` for a scalar). `<data hash>` is `blake3:<64 lowercase hex>` of the tensor's data bytes as stored (the bytes its `data_offsets` cover). `__metadata__` and the header's padding are left out. The hash doesn't depend on how the tensors are split into files, on the order of the files or on the header, so a re-sharded copy of the same tensors keeps it. Two files holding one tensor name are refused with `RRS-E1007`. The empty model (no tensors) is the BLAKE3 of the empty listing. | |
| Environment id | `cpu`, `cuda13`, `cuda126`, `rocm` (later `mps`; `rocm-<gfx arch>` only if wheels differ per arch). Each backend lock has a `compat` dependency group holding `transformers`. | |
| Node capability flags | `generate.inspectable`, `generate.fast`, `lens.live`, `sandbox.engine`, `transfer.resume`, `self_update`, `gym` | |
| Container labels | `rastai.node_id`, `rastai.run_id`, `rastai.job_id`, `rastai.sandbox_id` | |
| Session cookie | `rastai_session_<daemon id prefix>` | |
| Hash prefixes in file names | `<hash12>`: the first 12 hex digits | |

### 8.7 Long-term archive (MySQL or MariaDB, optional; M11)

SQLite stays the live store on every machine. The archive is an optional **long-term** copy (ADR-0035): each daemon replicates to it one way and idempotently, fed from its event logs and its index. It supersedes ADR-0003 decision 6 in part (no server database for the live store, but an optional archive) and amends ADR-0002 decision 7 (after a rebuild, the daemon fills pruned-run stubs from the archive, 8.2). MySQL 8.4 and 9.x and MariaDB are supported by the same code.

**Who writes it.** The owner's own MySQL or MariaDB on the LAN or a NAS, written only by the owner's machines. Each daemon has its own revocable MySQL user (password in the keychain account `archive.mysql`). Every row carries `source_id` (8.6). Nodes never get archive credentials.

**Data classes:**

| Class | What | Archived |
|---|---|---|
| Durable events | raw event records of run logs and the daemon log | always (when the project's data policy allows, below) |
| Index rows | `runs`, `run_tags`, job final states, checkpoint metadata, `run_metrics`, eval results, `artifacts` and `lineage` (metadata and hashes only), `command_journal` (redacted: it holds no conversation content, because `content` fields are redacted before the row is written, 5.1) | always (same policy rule) |
| Conversation data | `conversations`, `messages`, `annotations`, `gateway_log` | off by default; opt-in per project with `archive.include_conversations`; never for `local-only` projects; only into tables that report encryption (MySQL `ENCRYPTION='Y'`, MariaDB `ENCRYPTED=YES`), else `RRS-S5004` |
| Blobs | bytes in the blob target; metadata in `blob_objects` | pinned checkpoints, LoRA adapters, dataset snapshots (vault-class ones only under the opt-in, next row); never intermediate checkpoints |
| Vault-class blobs | any archivable blob whose lineage reaches a conversation (`pair_from`, `dataset_of`, `replay_of`, `analysis_of`), e.g. snapshots of datasets with inline preference rows or `examples[]` from conversations (`data/preferences.rrsdata`, `evals/votes.rrsdata`, a `dataset.from_conversations` dataset) | only when the project sets `archive.include_conversations` (the same rule as conversation rows); stored under `vault/<source_id>/ab/<hash>`; listed by conversation id in `vault_blob_links`, so `conversation.delete` can find them |
| Never | `tokens`, `nodes`, `plugins`, `projects`, settings, `undo_steps`, `transfers`, secrets, HF weights (only `model_ref` and hash) | never |

**Data policy.** The archive is a remote destination for the data policy (§24). A project's rows go only when its policy is `trusted-remote` or `any`; rows with no project follow the user-level `privacy.data_policy`. A project's policy is `privacy.data_policy` in its own `settings.json` (the project layer, 11.1); a project whose file can't be read counts as `local-only`. A `local-only` project is skipped and listed in `archive.status` with `RRS-C1009`, whose fix sets the policy in one click (`settings.set privacy.data_policy` at the project level). The egress badge shows `egress.active` (purpose `archive`) while a sync runs. TLS is required except over loopback or a Unix socket (`RRS-S5003`).

**Archive tables.** Every key starts with `source_id`. Created by additive, idempotent migrations under `GET_LOCK('rastai_archive_migrate')`.

| Table | Key | Other columns |
|---|---|---|
| `archive_meta` | (single row) | `schema_version`, `min_writer_version` (a daemon older than this refuses to write, `RRS-S5002`) |
| `event_records` | `source_id`, `log_id` (`run:<run_id>` or `daemon:<log_name>`), `sequence` | `event_type`, `run_id`, `emitted_unix_ms`, `body` (the protobuf `EventRecord` bytes), `crc32` |
| `runs` | `source_id`, `run_id` | `kind`, `state`, `project_id`, `node_id`, `parent_run_id`, `record_json`, `created_unix_ms`, `finished_unix_ms`, `pinned`, `deleted_unix_ms` (tombstone) |
| `run_tags` | `source_id`, `run_id`, `tag` | |
| `jobs` | `source_id`, `job_id` | `run_id`, `kind`, final `state`, `exit_code`, `error_code` |
| `checkpoints` | `source_id`, `checkpoint_id` | `run_id`, `step`, `is_best`, `pinned`, file hashes |
| `run_metrics` | `source_id`, `run_id`, `sequence`, `name` | `step`, `value`, `emitted_unix_ms` |
| `eval_results` | `source_id`, `eval_run_id`, `test_id` | `suite_id`, `model_ref`, `checkpoint_id`, `passed`, `score`, `result_hash` |
| `artifacts` | `source_id`, `artifact_id` | `kind`, `content_hash`, `size_bytes`, `created_unix_ms` |
| `lineage` | `source_id`, `from_id`, `to_id`, `relation` | |
| `command_journal` | `source_id`, `journal_id` | as 8.2, with `secret` and `content` fields redacted (no conversation content) |
| `tombstones` | `source_id`, `kind`, `id` | `deleted_unix_ms` (a `run.delete` hides the run; `archive.purge` removes it physically) |
| `blob_objects` | `content_hash`, `target` | `size_bytes`, `media_type`, `verified_unix_ms`, `source_id` (first writer) |
| `vault_blob_links` | `source_id`, `conversation_id`, `content_hash` | which vault-class blobs derive from a conversation; written with the blob's `blob_objects` row; `conversation.delete` removes the objects and the rows it lists |
| `conversations`, `messages`, `annotations`, `gateway_log` | `source_id` + the vault key | as 8.3; opt-in, encrypted tables only |
| views `v_runs`, `v_metrics` | | stable views for "export runs and metrics to MySQL"; their columns change only additively |

**Blob targets.** A folder target first (NAS, USB, NFS, SMB mount) with the blob store's `ab/<hash>` layout and `.incoming/` then rename; vault-class blobs (the data-class row above) go under `vault/<source_id>/ab/<hash>`. An S3-compatible target follows (M11-E04) with in-house SigV4 signing over `rastai-transport` HTTPS. **Object first, row second:** a `blob_objects` row exists only for bytes already in place. A restore checks BLAKE3 before it uses a byte.

**Sync.**
- Triggers: the indexer's commit, a timer (`archive.interval_seconds`, 60), `rastai archive sync`, and a catch-up at daemon start.
- At-least-once delivery with idempotent upserts. All SQL for writes is built in one function, `build_upsert`, tested against MySQL and MariaDB. `archive_cursors` (8.2) advance only after the MySQL commit.
- MySQL down: backoff from 5 s to 5 min; `archive.status` shows the lag; a warning after 24 h (`RRS-S5006`); local pruning pauses.

**Prune and delete are different.**
- **Prune** frees local space only. It touches only items the archive acknowledged and verified (cursor past them, `blob_objects.verified_unix_ms` set), never pinned items or running jobs. It leaves stub rows (`runs.archive_state = pruned`), and opening a pruned run restores it. Local pruning is **off** until `archive.prune_after_days` is set.
- **Delete** is user intent and reaches the archive. `conversation.delete` adds the archive to its "every copy" set: its archived rows and the vault-class blobs `vault_blob_links` lists for it (queued in `vault_changes` if the archive is down or disabled, 8.3). `run.delete` writes a tombstone. `archive.purge` with admin credentials removes rows and objects physically.

**Restore.** `archive.restore` (a run, a conversation, an artifact, or `source_id` with `all`) rewrites frames into `events.log`, checks every CRC (`RRS-S5008`) and indexes them through `apply_event_record`, the same path as live events.

**Crash safety.** kill -9 rows 20–24 of the crash matrix (platform flow 6.5): the archiver killed between the MySQL commit and the local ack; mid blob upload; a prune between the row delete and the file delete; a restore mid-write; a migration mid-statement.

**Option C, the MySQL dataset reader.** A `.rrsdata` source of kind `mysql` (5.2) is read by `rastai_data/readers/mysql_reader.py`, the only file importing PyMySQL. It streams a server-side cursor into the snapshot path (a JSONL or Parquet blob) and runs in a `data_import` job on the node.
- **Credential.** The node calls `NodeHubService.GetSecret` (purpose `mysql:<connection_name>`, 4.9) just before it spawns the `data_import` worker and passes the value in `RASTAI_SOURCE_SECRET`, an environment variable of that one process; never in `job.json`, logs or events. `rastai_worker` reads it once at start and removes it from `os.environ`.
- **Network.** `JobSpec.network_hosts` holds the one MySQL host; the daemon releases the credential only for that host and the reader connects only there. Ordinary worker jobs have no packet filter, so this is a permission, not a network sandbox (node layout §7.9).
- **Errors.** `RRS-D3005`–`RRS-D3009` (10.3); the message names the host and database, never the password or the full query.

The archive and the reader share the `MysqlConnection` type, one type-mapping table with golden fixtures in both languages (`fixtures/mysql/type-mapping/`), one TLS policy and one CI MySQL service.

```mermaid
flowchart LR
  LOGS[("Run logs and the daemon log")]
  IDX[("rastai.db index")]
  OUT[("vault.db vault_changes outbox")]
  BLOBS[("Local blob store")]
  ARCH["rastai-archive in the daemon"]
  CUR[("archive_cursors in rastai.db")]
  DB[("MySQL or MariaDB archive")]
  OBJ[("Blob target: folder, later S3")]
  LOGS --> ARCH
  IDX --> ARCH
  OUT --> ARCH
  BLOBS -->|"pinned checkpoints, adapters, snapshots"| ARCH
  ARCH -->|"1. bytes, then rename"| OBJ
  ARCH -->|"2. idempotent upserts, one transaction"| DB
  ARCH -->|"3. after the commit"| CUR
```

Not obvious: the numbered order is the crash contract. A kill between 2 and 3 re-sends rows the archive already has, which the upserts absorb (kill -9 row 20). Nothing is ever pruned locally before step 3 and a verified `blob_objects` row.

### 8.8 Network isolation for plugin modules

- A plugin Python module runs with the network off unless its manifest declares a network permission: the node starts it in a new user and network namespace (`unshare`), so only its job socket works.
- **Ubuntu 23.10 and later restrict unprivileged user namespaces.** The `.deb` ships an AppArmor profile (`tools/release/apparmor/rastai`, installed as `/etc/apparmor.d/rastai`) that grants `userns` to the installed `rastai` binary.
- **Where namespaces are still unavailable** (AppImage, other distributions, a removed profile): trusted, preinstalled first-party plugin modules (from `<install prefix>/share/rastai/plugins/`, content hash matching the release) run without the network namespace, with the warning `RRS-P2005`. A third-party module without network permission is refused with `RRS-P2001` and the fix text. A third-party module that declares network permission runs as before.

---

## 9. State Machines

Names only; the flow docs draw them. Terminal states are in **bold**.

### 9.1 Job

Job kinds: `serve_inspectable`, `train`, `eval`, `gym`, `lens`, `data_import`, `data_check`, `compile` (also `design.import`), `export`, `doctor_selftest`, `plugin_module` (Python); `download`, `transfer`, `serve_fast` (node-native); `daemon_task` (job commands whose work runs inside the daemon: `plugin.install`, `storage.gc`, `system.update.apply`, `project.export`, `project.import`, `archive.*` jobs, ...). There is no managed-vLLM kind in the prototype.

States: `queued`, `starting`, `running`, `paused`, `stopping`, **`succeeded`**, **`failed`**, **`cancelled`**, `lost`.

| Transition | Trigger |
|---|---|
| queued → starting | resources and lease granted |
| queued → cancelled | `job.cancel` before the job starts (no process, so no signal) |
| stopping → cancelled, daemon-written | a `download` whose cancel the node took (the daemon then recorded `running → stopping`) and that ended with `RRS-J3007` or vanished: recorded with no diagnostic, never resubmitted (4.4, M2-19). A `daemon_task` uses only the existing moves: written `starting`, then `running`, then its end; never `lost` (4.4) |
| queued → failed | `StartJob` refused for good: a request that can never fit (more sandboxes than `compute.sandbox_cap`, `RRS-R1009`), a job kind, backend or environment the node can't provide (`RRS-N0004`), a job naming a GPU without a passing self-test (`RRS-H1005`, 4.4), a `doctor_selftest` spec with fields the kind leaves empty (`RRS-J0001`, 4.4), or a run that already has a live job (`RRS-J3006`: nothing is written into the run folder, so the running copy's `job.json`, log and run state stay its own). A job that only has to wait (its environment listed but not ready, `RRS-H2006`, until `system.env.install` makes it ready, 4.4; GPUs or sandbox slots busy) stays `queued`. |
| starting → running | worker `Register` + `Hello` |
| starting → failed | spawn error (`RRS-J0001`), env missing, no `Register` within `WORKER_REGISTER_TIMEOUT_SECONDS` (60, `RRS-J0002`); exit 5 (`EXIT_EVENT_LOG_LOCKED`): another process holds the run's event-log lock, so the worker wrote nothing (`RRS-J3006`; the node and daemon take nothing from that log for this job and leave the run's state to the running copy, which keeps going; the run folder's `job.json` is this job's own, see "One live job per run" below, so the node finalizes it as usual) |
| running ↔ paused | `SignalJob PAUSE / RESUME` (step mode, gym step) |
| running or paused → stopping | `SignalJob CANCEL`, `STOP` or `TERMINATE` (meanings in 4.4); a paused worker still answers `Control` |
| running or stopping → succeeded | exit 0 with a final record (after `STOP`, the run is `completed` with reason `stopped`) |
| running or stopping → cancelled | exit 3 (`CANCEL` honored) |
| running or stopping → cancelled, reason `preempted` | exit 75 (SIGTERM honored, from `TERMINATE` or the OS); the run is `preempted` and resumable |
| any live state → cancelled | killed by a SIGKILL the node sent (`KILL`, or a `CANCEL`, `STOP` or `TERMINATE` past `STOP_GRACE_SECONDS`; `RRS-J1003`) |
| starting or running → failed | a `doctor_selftest` job whose launch made no progress (4.4): one the node's watchdog killed before its first `hardware.gpu_self_test_begun` (`RRS-J1003`), or one that died with no new verdict (its own code). A watchdog kill that gives a GPU its verdict is not the job's end: the node starts the next launch and the job stays `running` |
| running or stopping → failed | exit 1, 2 or 4, any other code, a crash, OOM (`RRS-J1002`), or a SIGKILL the node didn't send (`RRS-J1001`); exit 0 without a final `completed` record, exit 1 without a logged diagnostic and unknown codes give `RRS-J1004` |
| running → lost | node unreachable or process gone without an exit record |
| lost → running | node reconnects and the job is still alive (reattach: `Register`, token-hash check, then `Hello`) |
| lost → succeeded, failed or cancelled | node reconnects and reports the terminal state it recorded while unreachable; the daemon takes it from `ListJobs` and the replayed `events.log` |
| lost → failed | node back, the process is gone and nothing recorded its end (`RRS-J3002`); a worker that didn't re-register within `HOST_RECONNECT_TIMEOUT_SECONDS` (300, `RRS-J3003`); a `daemon_task` job lost with the daemon (`RRS-J3005`, never resubmitted on its own); a node-native `download` job whose node restarted (`RRS-J3007`: it died with the node, and a new job resumes from its partial files; the daemon sends a download that ended with `RRS-J3007` or `RRS-J3002`, and wasn't `stopping`, again on its own, at most 3 times per run, with the note `RRS-J3004`, 4.4, M2-19) |

**Worker exit codes** (`rastai_worker/exit_codes.py`): `0` OK, `1` failed (diagnostic in the log), `2` bad launch, `3` cancelled, `4` event log unwritable (`EXIT_EVENT_LOG_UNWRITABLE`, `RRS-S3002`), `5` event log locked by another writer (`EXIT_EVENT_LOG_LOCKED`, `RRS-J3006`: the worker wrote nothing to the log, not even a diagnostic, and printed the diagnostic to `stderr.log`), `75` preempted (SIGTERM, every kind). `WORKER_PROTOCOL_VERSION` = 1.

A node's reported job state (a `ListJobs` snapshot, a heartbeat or a replayed log) may skip states, but a report that moves a job back to `queued` or `starting` is ignored: a snapshot never takes a job backward, so a running job reported as queued doesn't launch again.

**One live job per run.** `runs/<run_id>/job.json` belongs to one job at a time, so the node admits a job only when its run has no live job. Checking and reserving are one step, done under one hold of the `JobTable` lock (`NodeState.jobs`): the node looks for a live job of the run (one in its `JobTable` that hasn't ended, or a `job.json` with no `final_state` whose recorded process is still running: its pid leads its own process group (`pid` equals `process_group_id`), the pid, process group, boot id and start ticks still match, and the process has not exited, a zombie counting as gone), and if there is none it enters the new job as the run's live job before it lets go of the lock. A run with a live job fails the new job `queued` → `failed` with `RRS-J3006`, and nothing is written into the run folder. The node writes `job.json` only after that reservation, and the reservation ends only after the job's terminal `job.json` (with `final_state`) is written, so a later job of the run can't write its `job.json` first. Exit 5 (`EXIT_EVENT_LOG_LOCKED`) is the backstop for a writer the node doesn't know is alive, such as a worker started by hand or one whose `job.json` was lost or damaged: that writer had no live `job.json`, so the one in the run folder is the refused job's own, and the node finalizes it with `final_state` `failed` as on any terminal state, never over another live job's. The final state also keeps a node restart from reading the running copy's log as this job's outcome (flows/platform.md 2.3).

### 9.2 Node connection

States: `unpaired`, `pairing`, `connecting`, `handshaking`, `connected`, `unreachable`, `incompatible`.

unpaired → pairing (`node.pair`) → connecting → handshaking → connected. connected → unreachable (3 missed heartbeats, `RRS-N2001`) → connecting (retry with backoff, `NODE_RECONNECT_BACKOFF_SECONDS` 1 doubling to 30) → connected (`RRS-N2003`). handshaking → incompatible (protocol version or capability mismatch) → connecting after `node.update`. pairing → unpaired on failure. Any state → unpaired on `node.unpair`. `NodeService.Handshake`, `NodeService.UpdateNode`, `WorkerService.Hello` and SIGTERM-as-preemption never change, so any version can update or stop any older one.

### 9.3 Model load

States: `unloaded`, `downloading`, `waiting_for_lease`, `loading`, `warming` (CUDA-graph capture, one capture stream per device; spike), `ready`, `evicting`, `failed`.

unloaded → downloading (missing weights) → waiting_for_lease → loading → warming → ready. ready → evicting (lease reclaimed or `model.unload`) → unloaded. Any state → failed (with code) → unloaded.

### 9.4 VRAM lease

Classes: `evictable` (chat, Psychology), `pinned` (training, gym, analyses). States: `requested`, `granted`, `reclaim_requested`, **`released`**, **`denied`**.

requested → granted / denied. granted → reclaim_requested → released (holder unloaded). granted → released (holder done). The worker applies `set_per_process_memory_fraction` from the granted bytes (`vram.py`, the `granted_leases` rule of 8.4).
- **Only pinned requests reclaim**, and only evictable leases, after `EVICTION_GRACE_SECONDS` (10) for the holder to finish its answer, then `KILL`. A pinned request with `may_reclaim_evictable = false` never reclaims (auto-run evals, analyses).
- An evictable request that doesn't fit is denied with `RRS-H3001`; the daemon may unload an idle model first (the runtime toggle's swap).
- After a chain (Teach it, RLHF) ends, the daemon reloads whatever it evicted.

### 9.5 Training run

Run kinds: `train`, `teach`, `rlhf`, `sweep`, `eval`, `lens`, `data_import`, `data_check`, `export`, `imported`, `external` (a notebook's `rastai.init()`), `doctor_selftest` (the self-test's run, 4.4: created → preparing → running → completed, or failed or cancelled; never checkpointed, paused, preempted or resumed; `run.list` (M5) leaves this kind out unless its arguments ask for it, and nothing prunes these runs in M2: each is a `run.json`, a small `events.log` and the job's logs).

States: `created`, `preparing` (environment, data snapshot, transfers, model load), `running`, `checkpointing`, `paused`, `preempted`, `resuming`, `verifying` (Teach it and RLHF chains only), **`completed`**, `failed`, `cancelled`.

`failed` and `cancelled` end the run but are terminal only when no complete checkpoint exists: `train.resume` reopens either one from its last complete checkpoint. `completed` is the only state that is always terminal.

- created → preparing → running ↔ checkpointing. preparing → failed (data, model or probe step failed). created → failed (the job refused its launch before any record: `RRS-J2001`, `RRS-T0002`).
- running → paused (`PAUSE`, or a full disk: a checkpoint write `RRS-T2001` or an event-log append `RRS-S3002`) → running (`RESUME`, after `storage.gc` or freed space). On a full disk the job stays `running` and keeps its lease, and the training state stays in memory. paused → completed / preempted / cancelled (`STOP`, SIGTERM or `CANCEL` while paused: the run doesn't go back to `running`; `STOP` and SIGTERM first write the checkpoint the disk refused, and the run fails if it still doesn't fit).
- running → preempted (SIGTERM, checkpoint written, exit 75) → resuming (auto-resume when `training.auto_resume`, or `train.resume`) → running. resuming → failed (no valid checkpoint, `RRS-T2004`).
- failed → resuming and cancelled → resuming (`train.resume`, only with a complete checkpoint). The new job runs under the same `run_id` and continues the same `events.log`.
- running → verifying → completed. running → completed / failed / cancelled. `STOP` (`train.stop`) gives `completed` with reason `stopped`; `CANCEL` (`job.cancel`) gives `cancelled` (4.4).
- Chain runs (Teach it, RLHF, sweeps) are sequenced by the daemon's chain driver, one Python job per step (`chain.step_started`, `chain.step_finished`).
- **A job can end in any live state** (9.1: `KILL` in any live state, a crash or OOM at any moment), so the bullets below name the ends each live run state has (M1-47). The ends each live state has are exactly the table's edges; in particular preparing has no edge to preempted or paused, and verifying none to preempted. Those gaps are deferred to M5 (#254, item 4):
  - created → failed (a spawn error, a bad launch, no `Register`, or a `KILL` before the worker's first record), created → cancelled (`job.cancel` of a queued job, or a `CANCEL` before the job's entry ran), created → preempted (SIGTERM before the entry ran);
  - checkpointing → paused (`RRS-T2001`, a full disk), preempted (SIGTERM: the checkpoint finishes, then the run is preempted), completed (`STOP`: that checkpoint is the final one), failed (a crash, OOM, a SIGKILL the node didn't send, or `RRS-T2001` on the SIGTERM path), cancelled (`CANCEL`, or `KILL` after the grace period);
  - paused → completed (`STOP`, reason `stopped`), preempted (SIGTERM), failed (a crash, a SIGKILL, exit 4), cancelled (`CANCEL` or `KILL`): a paused worker still answers `Control` and signals;
  - resuming → cancelled (`job.cancel`) and resuming → preempted (SIGTERM), before the resume restored its checkpoint.
- **preempted** is, like `failed` and `cancelled`, an ended but resumable state; until the owner decides 14 row 25, its only exit is resuming.
- **Who writes the final state.** The worker's edge writes it whenever the worker lives to the end (python layout 7.5). A job that ends without one (a `KILL`, a SIGKILL from elsewhere, a crash before the worker's first record, a spawn error, `job.cancel` of a queued job) has its run's final state written by the daemon, into its own log (7.3's emitter `daemon`), once the job's state is final and the run's tail has read the log to its end: `cancelled` for a cancelled job, `failed` for a failed one, and only when the run's indexed state isn't already `completed`, `failed`, `cancelled` or `preempted` and the move is one this section allows. A job that failed with `RRS-J3006` gets nothing written: the run belongs to the running copy (9.1).

### 9.6 Eval run

States: `created`, `resolving` (suite, model, judges), `generating`, `judging`, `scoring`, **`passed`**, **`failed`**, **`errored`**, **`cancelled`**.

created → resolving → generating → judging (skipped when no judge) → scoring → passed / failed. Any → errored (could not run) or cancelled. `failed` means tests failed; `errored` means the suite could not be evaluated. A judge counts only after calibration reaches `eval.judge_min_agreement` (0.8) on at least `eval.judge_min_labels` (10) hand-labeled examples (`RRS-V1001`, `RRS-V1002`).

### 9.7 Plugin install

States: `discovered`, `resolving` (engines, capabilities, plugin deps), `awaiting_trust`, `installing` (unpack, verify hashes, `uv sync` from the plugin lockfile), `installed`, `enabled`, `disabled`, `incompatible`, `failed`, **`uninstalled`**.

discovered → resolving → awaiting_trust → installing → installed → enabled. resolving → incompatible (with a diagnostic, never a crash). enabled → incompatible (an update of the app removed a capability) → resolving (after a plugin update). enabled ↔ disabled. awaiting_trust → uninstalled (trust prompt declined, `RRS-P2002`). Any → failed. installed/disabled → uninstalled. An update that adds permissions goes back to awaiting_trust. installed → incompatible and installed → awaiting_trust: every start checks an installed plugin again (platform flow 7.3), and a dev folder counts as installed.

### 9.8 Sandbox

States: `requested`, `pulling`, `creating`, `running`, `paused` (step mode), `stopping`, **`removed`**, `failed`, `orphaned`.

requested → pulling → creating → running ↔ paused. running → stopping → removed. Any → failed → removed. A container with Rastai labels but no live owner → orphaned → removed (orphan sweep).

### 9.9 Run archive state (M11)

`runs.archive_state`: `local`, `archived`, `pruned`.

local → archived (the archiver's cursor passed the run's log and rows, and its archived blobs are verified). archived → pruned (`archive.prune_after_days` set, the run not pinned and not running; `archive.pruned`). pruned → archived (opening the run restores it; `archive.restored`). A `run.delete` removes the local run in any state and leaves a tombstone in the archive; `archive.purge` removes the tombstoned rows physically.

---

## 10. Error Catalog

- **Format:** `RRS-<letter><4 digits>`, e.g. `RRS-E1003`. Codes are never reused. A retired code stays in the catalog marked `retired`.
- **Third-party plugin codes:** `PLG-<plugin_id>-<4 digits>`, from the plugin's own `catalog/errors.json`, shown by the same renderer (`RuntimeCatalog`, `add_plugin_catalog`).
- **Source:** `catalog/errors/RRS-<letter>.json`, first-party plugin catalogs in `plugins/<name>/catalog/`. Codegen (`rastai-catalog-codegen`) writes Rust constants (`rastai-diag`), `@rastai/catalog` and `rastai_plugin.catalog`. `catalog/README.md` maps draft numbers that were withdrawn (10.2).
- **Entry fields:** `code`, `severity` (error/warning/info), `title`, `message` (with `{placeholders}`), `basic_text` (plain English), `fix_text`, `fix_command_id` (optional; drives the fix button), `docs_anchor`, `retired`.
- **New numbers are added to 10.3 first** (this file), inside the owner's range. A layout doc may name a code only after it is here.

### 10.1 Ranges

| Prefix | Area | Owner | Ranges |
|---|---|---|---|
| `RRS-E` | Formats and validation | `rastai-formats` | 0001–0999 syntax · 1000–1999 structure · 2000–2999 meaning (shapes, references, ranges, cycles) · 3000–3999 environment warnings · 4000–4999 versions and migrations · 5000–5999 untrusted-import limits (size, depth, zip bomb, zip slip) · 6000–6499 safetensors (strict contract) · 6500–6999 GGUF · 7000–7999 importers (HF config, torch.export, ONNX, conversations) |
| `RRS-P` | Plugins | plugin host, SDKs | 0001–0999 manifest · 1000–1999 engines and capability negotiation · 2000–2999 permissions, trust and isolation · 3000–3999 install, dependencies, lockfiles, plugin data · 4000–4099 plugin module runtime · 4100–4199 iframe bridge and plugin UI · 5000–5999 SDK tooling (new, dev, test, lint, pack, codegen) · 6000–6999 registry and signing (Phase 2) · 7000–7999 licensing |
| `RRS-C` | Commands and API | `rastai-core`, `rastai-server`, `rastai-mcp` | 0001–0399 dispatch, arguments and settings files · 0400–0499 event stream · 0500–0599 the process's environment (home folder, random source) · 1000–1999 auth, scopes, Host/Origin, sessions, data policy · 2000–2999 undo · 3000–3999 MCP |
| `RRS-S` | Storage and durability | `rastai-store`, `rastai-archive` | 0001–0999 databases · 1000–1999 blob store · 2000–2999 event logs · 3000–3999 disk, quotas, GC, snapshots · 4000–4999 secrets and keychain · 5000–5999 long-term archive |
| `RRS-N` | Nodes, transport, remote | `rastai-node`, `rastai-transport` | 0001–0999 handshake and versions · 1000–1999 pairing and SSH · 2000–2999 heartbeat and reachability · 3000–3999 downloads and transfers · 4000–4999 self-update |
| `RRS-H` | Hardware and environments | `rastai-node` | 0001–0999 detection · 1000–1999 numerical self-test · 2000–2999 uv environments · 3000–3999 VRAM leases and OOM · 4000–4999 drivers and backends |
| `RRS-J` | Jobs and worker protocol | `rastai-node`, `rastai_worker` | 0001–0999 lifecycle · 1000–1999 crash and exit causes · 2000–2999 worker protocol · 3000–3999 reattach |
| `RRS-G` | Gateway and inference | `rastai-gateway` | 0001–0999 endpoints and requests · 1000–1999 tokenization and chat templates · 2000–2999 API adapters · 3000–3999 Fast runtime (llama-server) and twins · 4000–4999 logging, retention, incognito |
| `RRS-M` | Model runtime | `rastai_models` | 0001–0999 compiler (0600–0699 Eject and ONNX) · 1000–1999 families and import mapping · 2000–2999 weight loading · 3000–3999 parity · 4000–4999 decode and CUDA graphs · 5000–5999 placement across GPUs |
| `RRS-T` | Training | `rastai_train` | 0001–0999 recipe config (0200–0299 RLHF gate) · 1000–1999 data loading · 2000–2999 checkpoint and resume · 3000–3999 numerical (NaN, divergence) · 4000–4999 export |
| `RRS-D` | Data | `rastai_data` | 0001–0999 task detection · 1000–1999 converters · 2000–2999 checks (dedupe, leakage, PII) · 3000–3999 sources (HF, URL, MySQL) · 4000–4999 run-log import |
| `RRS-R` | Agent Gym and sandboxes | `rastai_rl`, `rastai-sandbox` | 0001–0999 harness · 1000–1999 sandbox manager · 2000–2999 rollouts · 3000–3999 MCP tools |
| `RRS-L` | Psychology plugin | `rastai_psychology`, `rastai_lens` | 0001–0999 replay · 1000–1999 live panel · 2000–2999 SAEs · 3000–3999 interventions · 4000–4999 offline analyses |
| `RRS-V` | Evaluation plugin | `rastai_eval` | 0001–0999 suites and tests · 1000–1999 judges · 2000–2999 metrics · 3000–3999 benchmarks |
| `RRS-U` | UI client and desktop | `@rastai/client`, `apps/web`, `apps/desktop` | 0001–0099 connection and session · 0100–0199 desktop shell · 1000–1999 rendering (WebGL2 unavailable, etc.) |

Rules:
- Every user-facing error has a code. Library code returns typed errors; the edge (command dispatch, HTTP handler, CLI main, worker main) maps them to a `Diagnostic`.
- A Python worker reports failure as a `Diagnostic` in its last `job.state_changed`, never as a bare traceback. The traceback goes to `stderr.log`.
- **One data-policy refusal:** `RRS-C1009`, raised by `rastai-server`'s `check_data_policy` before anything starts, for API chats, remote nodes, judges, transfers and the archive alike (plan §10 row 37).

### 10.2 Collisions settled in v1.1

Earlier drafts gave some numbers two meanings. Each number below keeps one; the other meaning moves.

| Number | Keeps | The other meaning moves to |
|---|---|---|
| `RRS-P2001` | third-party plugin module refused: no user namespaces (node layout, 8.8) | iframe called a command outside its granted scopes → `RRS-P2004` |
| `RRS-P4001`–`P4003` | plugin module crashed, didn't answer, crashed repeatedly (platform flow, control-plane layout) | bridge: malformed message → `RRS-P4101`, too many calls in flight → `P4102`, message too large → `P4103`; iframe didn't initialize (was `P4004`) → `P4104`; plugin UI threw (was `P4005`) → `P4105` |
| `RRS-N3010` | waiting for another program's download (node layout) | transfer cancelled → `RRS-N3012` |
| `RRS-N2002` | the connection to a node dropped; its streams ended (designer-gym-remote) | node reconnected → `RRS-N2003` |
| `RRS-N3007`, `RRS-N3009` | HF token missing or rejected; download retries used up (platform flow) | transfer cancelled → `RRS-N3012`; data policy → `RRS-C1009` |
| `RRS-C1002` | not signed in, or unknown credential | missing scope → `RRS-C1005` |
| `RRS-H3005` | process uses more GPU memory than its lease | host out-of-memory killer → `RRS-J1002` |
| `RRS-H3007` | out of GPU memory inside any job step (the wider text) | none |
| `RRS-H3004` | info (not error): model being evicted | none |

**Withdrawn draft numbers** (never in a catalog; `catalog/README.md` lists them for readers of old drafts):
- data-policy meanings of `RRS-G0006` (inference v1; the number now means "node unreachable"), `RRS-G0008`, `RRS-D3004`, `RRS-N3009` (designer draft; the number now means "download retries used up") and `RRS-V1003` → `RRS-C1009`;
- `RRS-G3011` (vLLM unavailable): the managed vLLM engine left the prototype;
- `RRS-V0002` → `RRS-V0101`; `RRS-J3001` → `RRS-J3002`; `RRS-J0003` → `RRS-J1003`;
- inference flow drafts: `G0003` → `G0005`; `G0007` (stall) and `G0008` (busy) → `G0009`; `G0009` (no twin) → `G3009`; `G1001`/`G1002` (template, prompt length) → `G1002`/`G1005`; `G1003` (twin mismatch) → `G3010`; `G2005` → `G2002`; `G2006` → `C1005`; `G3001` → `G3005`; `G3002`–`G3004` (startup) → `G3002`; `G3005` (died serving) → `G3003`; `G3006` (no GGUF) → `G3008`; `G4001` (incognito) → `L0006`; `H3002` → `H3006`; `H3003` → `H3007`; `S3001` (disk full while writing) → `S3002`; `L0004`–`L0006` → `L0003`–`L0005`; `L1001`, `L3001` (needs Inspectable) → `G3004`; `L1002`, `L1003` → `L1001`, `L1002`; `L3002`, `L3003`, `L3005`, `L3006` → `L3001`, `L3002`, `L3003`, `L3004`; `L3004` (preset for other weights) → `G0010`.

### 10.3 Codes assigned so far

The seed for `catalog/errors/` (M1-13 wrote the JSON files from this list). Every core code is in the catalog, so only the plugins' rows carry a marker: the `RRS-L` rows (M4) and the `RRS-V` rows (M5), because those codes live in the plugins' own catalogs, written by M4-E01 (`plugins/psychology/catalog/`) and M5-E01 (`plugins/evaluation/catalog/`). `check-names` fails a code listed here without a marker that the catalog lacks (12.6). Titles only; the catalog adds messages, plain-English text and fixes.

**`RRS-E`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-E0001` | error | JSON syntax error at a line and column |
| `RRS-E0002` | error | File is not valid UTF-8 |
| `RRS-E0003` | error | Duplicate key in a JSON object |
| `RRS-E0004` | error | NaN or Infinity is not valid JSON |
| `RRS-E1001` | error | Required field missing |
| `RRS-E1002` | error | Field has the wrong kind |
| `RRS-E1003` | error | Unknown field |
| `RRS-E1004` | error | Value is not one of the allowed values |
| `RRS-E1005` | error | The `type` field doesn't match the file extension |
| `RRS-E1006` | error | A value can't be written as JSON (a bug: a map whose keys aren't strings) |
| `RRS-E1007` | error | A safetensors layout can't be planned or hashed (a set of weights that can't be laid out or identified as one model) |
| `RRS-E1008` | error | A zip can't be written as asked (`write_zip_stored`: a name the reader would refuse, a duplicate name, a source whose bytes differ from its declared size, or an archive that would need ZIP64, which M2 doesn't write) |
| `RRS-E2001` | error | Reference doesn't resolve |
| `RRS-E2002` | error | Shapes don't match along a graph edge |
| `RRS-E2003` | error | Graph has a cycle with no recurrent node |
| `RRS-E2004` | error | Input ranges overlap |
| `RRS-E2005` | error | Duplicate id (graph node, test, tool, task; at compile, a stamped node path, parameter name or observation point name that two nodes share) |
| `RRS-E2006` | error | Value isn't in its required form (a theme color that isn't `#rrggbb`, a malformed plugin or command id in a manifest, a project's default node, a ModelSpec op attribute, input range, default size, weights source, or a block instance's `repeat`; at compile, a block instance's `train_mode` other than `train` or `observe` false, refused until the owner decides what they mean, and a tied unembedding without exactly one embedding of its shape) |
| `RRS-E2007` | error | Graph node input isn't connected exactly once (a ModelSpec op's input with no edge or input map entry, or with two) |
| `RRS-E3001` | warning | File requires a plugin that isn't installed or enabled (error when an action needs it) |
| `RRS-E3002` | warning | No handler for this file type |
| `RRS-E3003` | warning | Model has more parameters than the dataset has tokens (from-scratch objective; the live-stats data warning) |
| `RRS-E4001` | info | File from a newer schema version; opened read-only |
| `RRS-E4002` | error | Migration step failed |
| `RRS-E5001` | error | Zip entry escapes its folder (zip slip) |
| `RRS-E5002` | error | Zip exceeds size or ratio caps (zip bomb), or a deflate stream holds more output than its entry declares. The ratio cap (200:1) applies only to an entry declaring more than 1 MiB (layout 4.5 says why); the entry count, total size and shared-bytes checks apply to every entry |
| `RRS-E5003` | error | File is larger than the import limit |
| `RRS-E5004` | error | JSON nested deeper than the import limit |
| `RRS-E5005` | error | Graph has more nodes or parameters than the import limit |
| `RRS-E5006` | error | JSON has more values than the import limit |
| `RRS-E5007` | error | Zip is cut short or its records disagree (a bad offset, a size or checksum, two entries sharing archive bytes, a damaged or short deflate stream) |
| `RRS-E5008` | error | Zip uses a feature Rastai doesn't read: encryption, several disks, or a method other than stored or deflate |
| `RRS-E6001` | error | Safetensors: file is shorter than the 8-byte header length |
| `RRS-E6002` | error | Safetensors: header length points past the end of the file |
| `RRS-E6003` | error | Safetensors: header is over the 100 MB limit |
| `RRS-E6004` | error | Safetensors: header is not valid UTF-8 JSON (includes NaN and trailing bytes) |
| `RRS-E6005` | error | Safetensors: header is not a JSON object |
| `RRS-E6006` | error | Safetensors: header has duplicate keys |
| `RRS-E6007` | error | Safetensors: a tensor entry is not an object |
| `RRS-E6008` | error | Safetensors: unsupported dtype |
| `RRS-E6009` | error | Safetensors: shape is not a list of non-negative integers |
| `RRS-E6010` | error | Safetensors: `data_offsets` is not two integers |
| `RRS-E6011` | error | Safetensors: `data_offsets` fall outside the data section (reversed, past the end, or beyond 64 bits) |
| `RRS-E6012` | error | Safetensors: the shape's byte size overflows 64 bits |
| `RRS-E6013` | error | Safetensors: the shape's byte size doesn't match the offsets |
| `RRS-E6014` | error | Safetensors: tensors overlap |
| `RRS-E6015` | error | Safetensors: gap in the data section |
| `RRS-E6016` | error | Safetensors: bytes at the end belong to no tensor |
| `RRS-E6017` | error | Safetensors: `__metadata__` must map strings to strings |
| `RRS-E6501` | error | GGUF: not a GGUF file (bad magic) |
| `RRS-E6502` | error | GGUF: unsupported version (only 3 is read) |
| `RRS-E6503` | error | GGUF: header ends before its declared key-values or tensor infos |
| `RRS-E6504` | error | GGUF: a count, string or array length is over the import limit |
| `RRS-E6505` | error | GGUF: unknown value type or tensor type |
| `RRS-E6506` | error | GGUF: a tensor's data lies outside the file |
| `RRS-E7001` | warning | `config.json` has no `model_type` or `architectures`; imported as one opaque graph node |
| `RRS-E7002` | warning | Unsupported config feature or unmapped tensors; the owning block is opaque |
| `RRS-E7003` | warning | The repo declares remote code (`auto_map`); Rastai never runs it |
| `RRS-E7004` | error | The `.pt2` archive holds pickled data; refused |
| `RRS-E7005` | warning | An ONNX op has no ModelSpec mapping; imported as opaque |
| `RRS-E7006` | error | Weight shapes don't match the config; compile refused |

**`RRS-P`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-P0001` | error | Plugin manifest invalid |
| `RRS-P0002` | error | Plugin id reserved or already installed |
| `RRS-P0004` | error | Plugin command id outside the plugin's namespace or in a reserved area |
| `RRS-P0005` | error | Plugin command type missing from `types.json` |
| `RRS-P0006` | error | Plugin contributes to an extension point it doesn't require |
| `RRS-P0101` | error | Manifest declares a panel, section or view that the UI didn't register |
| `RRS-P0102` | error | The UI registered an id the manifest doesn't declare |
| `RRS-P0103` | error | Python `register()` names differ from the manifest's ids |
| `RRS-P1001` | error | Plugin's engines range excludes this plugin API |
| `RRS-P1002` | error | Required capability not provided |
| `RRS-P1003` | error | Experimental API used without the flag |
| `RRS-P1004` | error | Plugin command not available yet (L0 stub, ADR-0017) |
| `RRS-P2001` | error | User namespaces unavailable: a third-party plugin module without network permission can't be isolated; refused (fix: install the AppArmor profile or grant network) |
| `RRS-P2002` | info | Trust prompt declined |
| `RRS-P2003` | error | Plugin archive (`.rrsplugin`) changed since the trust prompt |
| `RRS-P2004` | error | Iframe called a command outside the plugin's granted scopes |
| `RRS-P2005` | warning | User namespaces unavailable: a first-party plugin module runs without network isolation |
| `RRS-P3001` | error | Plugin dependency missing or unsatisfiable |
| `RRS-P3003` | error | Plugin lockfile conflicts with the base environment |
| `RRS-P3004` | error | Plugin install interrupted |
| `RRS-P3005` | warning | (L2) Plugin data from a newer version of this plugin; opened read-only (fix: update the plugin) |
| `RRS-P4001` | error | Plugin module crashed |
| `RRS-P4002` | error | Plugin module didn't answer in time |
| `RRS-P4003` | error | Plugin module crashed repeatedly; plugin disabled |
| `RRS-P4101` | error | Malformed bridge message |
| `RRS-P4102` | error | Too many bridge calls in flight |
| `RRS-P4103` | error | Bridge message too large |
| `RRS-P4104` | error | Iframe didn't initialize in time |
| `RRS-P4105` | error | Plugin UI threw while loading or registering |
| `RRS-P5001` | error | Unknown template |
| `RRS-P5002` | error | Target folder for `plugin new` is not empty |
| `RRS-P5003` | error | Generated plugin types are out of date |
| `RRS-P5004` | error | `types.json` is invalid |

**`RRS-C`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-C0001` | error | Unknown command |
| `RRS-C0002` | error | Invalid command arguments |
| `RRS-C0003` | error | Command belongs to a disabled or missing plugin |
| `RRS-C0004` | error | Idempotency key reused with different arguments |
| `RRS-C0005` | warning | Command interrupted by a daemon restart |
| `RRS-C0006` | warning | The daemon is running a different app version; restart it |
| `RRS-C0007` | error | Command retired; use its replacement |
| `RRS-C0008` | error | Update in progress; try again in a moment |
| `RRS-C0009` | error | A settings file doesn't parse; fix the file first (it is never overwritten) |
| `RRS-C0010` | error | Command not available yet: its handler isn't built (L0 stub, ADR-0017); for `system`, `settings`, `token`, `command`, `job`, `project`, `file`, `document`, `workspace`, `artifact` and `tutorial` commands, except the hardware ones |
| `RRS-C0011` | warning | List cut at its limit: a list command returned its first `{limit}` items (in M2, `model.list` past 10,000 rows, 6.6) |
| `RRS-C0012` | error | A model setting (`{key}`, such as `inference.default_model`) holds `{value}`, which isn't an `hf:` model ref Rastai can use (fix: `settings.set` of that key; M2-21, `system.first_run.status`'s model step, 6.8) |
| `RRS-C0401` | warning | Events missed outside the daemon's bus buffer; the client refetches state |
| `RRS-C0501` | error | No home folder for the data folders (set `RASTAI_HOME`, or `HOME` on Linux and macOS and `USERPROFILE` on Windows) |
| `RRS-C0502` | error | The operating system's random source can't be read |
| `RRS-C1001` | error | No free port in 47820–47829 |
| `RRS-C1002` | error | Not signed in, or unknown credential |
| `RRS-C1003` | error | Host header not allowed |
| `RRS-C1004` | error | Origin not allowed |
| `RRS-C1005` | error | Scope not granted |
| `RRS-C1006` | error | Token revoked |
| `RRS-C1007` | error | Login code expired or already used |
| `RRS-C1008` | error | Owner token's mode is any mode other than 0600 (readable or writable by group or others); the daemon refuses to start (fix: `chmod 600 <path>`) |
| `RRS-C1009` | error | The project's data policy forbids this (fix: `settings.set privacy.data_policy` at the project level, or the user level outside a project; one click) |
| `RRS-C1010` | error | The owner token can't be read or created; the daemon refuses to start. Raised when the file or its folder isn't readable or writable, the path is a folder, or the file doesn't hold a 64-lowercase-hex token (8.1) (fix: check the permissions of the file and its folder, or delete the file so the next start writes a new one) |
| `RRS-C2001` | info | Nothing to undo or redo |
| `RRS-C2002` | info | Document changed outside Rastai; undo history cleared |
| `RRS-C3001` | error | Malformed MCP request |
| `RRS-C3002` | error | MCP bridge has no token |

**`RRS-S`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-S0001` | error | Another daemon owns this data directory |
| `RRS-S0002` | error | Database schema is newer than this app |
| `RRS-S0003` | error | `rastai.db` integrity check failed (fix: `rastai storage rebuild-index`) |
| `RRS-S0004` | error | Data directory not writable |
| `RRS-S0005` | error | `vault.db` integrity check failed; chat is off until it is recovered (fix: `storage.vault.recover`, L2) |
| `RRS-S0006` | error | Saved data couldn't be read (a database: an I/O error, or the database stayed busy past the timeout; SQLite's reason is attached; a damaged file is `RRS-S0003` or `RRS-S0005`; also an event log that can't be opened or read, with the operating system's reason, 7.1, and a blob or a file being stored that can't be read, 8.4) |
| `RRS-S0007` | error | The runtime folder or its `daemon.lock` isn't private to this user (a symbolic link, another user's, or open to group or others); refused before anything is written (fix: remove it, or set `XDG_RUNTIME_DIR`) |
| `RRS-S1001` | error | Blob hash mismatch; quarantined |
| `RRS-S1002` | error | Referenced blob missing |
| `RRS-S2001` | info | Torn tail in an event log ignored |
| `RRS-S2002` | error | Event log corrupt: a bad frame before the end of the file |
| `RRS-S2003` | error | Event sequence gap |
| `RRS-S2004` | error | Event log record refused: a run's log may not carry it (it names another run, its payload only the daemon's log carries, or it would take over another run's checkpoint, change an existing artifact or link lineage a run's log may not give); the run's log counts as damaged there (7.1) |
| `RRS-S3001` | error | Not enough free disk space |
| `RRS-S3002` | error | Disk full during a write |
| `RRS-S3003` | error | Storage quota exceeded |
| `RRS-S3004` | warning | (L2) Database snapshot skipped or failed (not enough space, or the copy failed its check); older snapshots kept |
| `RRS-S3005` | error | Write failed for a reason other than a full disk (the operating system's reason is attached; a full disk is `RRS-S3002`) |
| `RRS-S3006` | error | Storage, archive or secret command not available yet (L0 stub, ADR-0017) |
| `RRS-S4001` | warning | OS keychain unavailable; secrets kept in Rastai's encrypted file `secrets.enc` (8.5). In M2-18 the production keychain is not wired in yet (#322), so each write that lands in the file carries it once on its result |
| `RRS-S4002` | error | The OS keychain refused to read a secret (`locked`, `access_denied`); the lookup doesn't fall through to `secrets.enc` (8.5). Raised only once a keychain is wired in (#322) |
| `RRS-S4003` | error | The OS keychain refused to remove a secret (`locked`, `access_denied`); nothing is removed (8.5). Raised only once a keychain is wired in (#322) |
| `RRS-S4004` | error | A secret the caller needs isn't in `secrets.enc` and the OS keychain isn't answering: it may be kept there, or it was never saved (8.5). Never for a lookup that can go on without the secret, and never when there is no keychain at all |
| `RRS-S4005` | error | `secrets.enc` or `secrets.key` has a mode other than 0600 (for example open to group or others, or 0400); refused before it is read or written (fix: `chmod 600 <path>`) |
| `RRS-S4006` | error | `secrets.enc` or `secrets.key` can't be read: an I/O error, a missing key beside an existing `secrets.enc`, a damaged file, or a decrypt that fails authentication; never written over (8.5) |
| `RRS-S4007` | error | `NodeHubService.GetSecret` refused: an unknown purpose, a purpose the job's kind doesn't allow, or a job that isn't live and running on the calling node (4.9) |
| `RRS-S4008` | warning | The OS keychain isn't answering, so a `secret.delete` or `secret.list` used only `secrets.enc`; a copy the keychain may hold was left as it is (8.5) |
| `RRS-S5001` | error | Archive database unreachable; retrying with backoff |
| `RRS-S5002` | error | Archive schema needs a newer Rastai (`min_writer_version`); this daemon stops writing to it |
| `RRS-S5003` | error | Archive connection without TLS refused (only loopback or a Unix socket may skip TLS) |
| `RRS-S5004` | error | Archive table doesn't report encryption; conversations are not archived there |
| `RRS-S5005` | error | Archive credentials missing or rejected |
| `RRS-S5006` | warning | Archive more than 24 hours behind; local pruning paused |
| `RRS-S5007` | error | Archived blob failed its BLAKE3 check |
| `RRS-S5008` | error | Archived event frame failed its CRC check; restore stopped |
| `RRS-S5009` | error | Prune refused: the item is pinned, running, or not yet acknowledged and verified by the archive |
| `RRS-S5010` | error | Archive purge needs admin credentials |
| `RRS-S5011` | info | Archive migration waiting for another daemon's migration lock |
| `RRS-S5012` | error | Archive blob target unavailable or not writable |

**`RRS-N`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-N0001` | error | Node protocol version not supported |
| `RRS-N0002` | error | Daemon key not paired with this node |
| `RRS-N0003` | error | A node is already running on this machine |
| `RRS-N0004` | error | The node lacks a capability this request needs |
| `RRS-N0005` | error | Node, transfer or Hugging Face command not available yet (L0 stub, ADR-0017) |
| `RRS-N0006` | error | An identity key (`node.key`, `daemon.key`) or the pinned daemon keys (`paired_daemons.json`) can't be read, created or written, are damaged, or are open to group or others |
| `RRS-N0007` | error | Handshake refused: the daemon's clock is more than 5 minutes off the node's, or its nonce was used before |
| `RRS-N0008` | error | No such node: `node.status` named a node id this daemon doesn't know |
| `RRS-N0009` | error | A node call carried no session token, or not the current handshake's (`rastai-session-token`, 4.4); refused with gRPC status `UNAUTHENTICATED` |
| `RRS-N1001` | error | SSH authentication failed |
| `RRS-N1002` | error | SSH host key changed; refused |
| `RRS-N1003` | info | Unknown SSH host key; confirm the fingerprint |
| `RRS-N1004` | error | Remote OS or CPU architecture not supported |
| `RRS-N1005` | warning | Linger unavailable; the node stops when you log out |
| `RRS-N1006` | error | `ssh` binary not found |
| `RRS-N1007` | error | Rastai isn't installed on the host |
| `RRS-N1008` | error | SSH connection timed out or the host is unreachable |
| `RRS-N1009` | error | No free local port for the tunnel |
| `RRS-N2001` | warning | Node unreachable (three missed heartbeats) |
| `RRS-N2002` | warning | Connection to the node dropped; its streams ended |
| `RRS-N2003` | info | Node reconnected; jobs reattached |
| `RRS-N2004` | error | Local socket not reachable: nothing is listening at its path |
| `RRS-N2005` | error | Socket folder is owned by another user, open to group or others, or not a folder; refused (fix: remove it; it is created again with mode 0700) |
| `RRS-N2006` | error | The peer of a local socket is another user; connection refused |
| `RRS-N2007` | error | Local socket can't be created: its folder or the socket file is unusable (a live socket or a non-socket file is in the way) |
| `RRS-N2008` | error | Local connection failed or timed out mid-request |
| `RRS-N2009` | error | Local sockets aren't supported on this platform yet (Windows named pipes come with tier 2) |
| `RRS-N2010` | warning | A node didn't answer a call a `read` command makes for part of its result; the result leaves that part out (`model.inspect`'s fits per GPU, 6.6) |
| `RRS-N3001` | error | Transfer path outside the allowed folders |
| `RRS-N3002` | error | Transfer chunk at the wrong offset |
| `RRS-N3003` | error | Transferred file hash mismatch |
| `RRS-N3004` | error | Model repository or file not found |
| `RRS-N3005` | error | Gated model: license not accepted or no access |
| `RRS-N3006` | error | Offline mode: download refused |
| `RRS-N3007` | error | Hugging Face token missing or rejected |
| `RRS-N3008` | error | Outbound HTTPS request without an egress tag (bug) |
| `RRS-N3009` | error | Download interrupted; retries used up (resumable) |
| `RRS-N3010` | info | Waiting for another program's download of this file |
| `RRS-N3011` | error | Another program held this file's download lock for 10 minutes |
| `RRS-N3012` | info | Transfer cancelled; partial file kept |
| `RRS-N3013` | error | Redirect refused: no target, or more than 5 hops (not retried) |
| `RRS-N3014` | error | The Hugging Face Hub is busy or unreachable on one of the daemon's Hub API requests (whoami, repository metadata, the license probe): 429, 5xx or a network error; not the token (`RRS-N3007`) |
| `RRS-N3015` | error | A redirect on one of the daemon's Hub API requests (whoami, repository metadata) refused (not retried); a redirect on the license probe is access granted, not this |
| `RRS-N3016` | error | The Hub listed a different commit than the job's planned `commit` (4.4, M2-19); nothing was downloaded |
| `RRS-N3017` | error | A Hub answer (a listing's file name, blob id or commit) names something Rastai refuses; the listing is refused as a whole, before any `files[]` selection, and nothing was downloaded (6.6; the node's downloader moves its listing checks to it from `RRS-N3001` in M2-19's code) |
| `RRS-N4001` | error | Update signature or hash invalid |
| `RRS-N4002` | error | Update download failed |
| `RRS-N4003` | warning | Update would make installed plugins incompatible |
| `RRS-N4004` | info | Update waiting for running jobs |
| `RRS-N4005` | error | The new version failed its health check; the previous version was restored |

**`RRS-H`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-H0001` | info | No usable GPU; running on CPU |
| `RRS-H0002` | warning | A detection tool failed or timed out; profile is partial |
| `RRS-H0003` | error | Hardware or environment command (`system.doctor`, `system.hardware`, `system.env.*`) not available yet (L0 stub, ADR-0017) |
| `RRS-H1001` | error | Numerical self-test mismatch against the CPU reference or between two identical runs; GPU not used |
| `RRS-H1002` | error | Self-test could not run a kernel |
| `RRS-H1003` | error | Self-test exceeded its time budget |
| `RRS-H1004` | warning | Self-test: decode graph capture failed on this GPU; eager decode used there |
| `RRS-H1005` | error | GPU not cleared by the self-test (verdict failed, missing or stale); no job runs on it (`StartJob`, 4.4) |
| `RRS-H2001` | error | Uv missing or its hash is wrong |
| `RRS-H2002` | error | Environment lockfile can't be installed on this platform |
| `RRS-H2003` | error | Environment import check failed |
| `RRS-H2004` | error | Environment sync failed (network or package index) |
| `RRS-H2005` | error | A package's hash doesn't match the lockfile |
| `RRS-H2006` | error | Environment not installed or incomplete: the reason a Python job waits `queued` until `system.env.install` makes it ready (4.4, M2-19); the node itself refuses an environment it doesn't know with `RRS-N0004` |
| `RRS-H3001` | error | Not enough GPU memory for this lease (holders listed) |
| `RRS-H3004` | info | Model is being evicted; generation stopped |
| `RRS-H3005` | warning | Process uses more GPU memory than its lease |
| `RRS-H3006` | error | Out of GPU memory while loading |
| `RRS-H3007` | error | Out of GPU memory inside a job step (training, eval, analysis, generation) |
| `RRS-H3008` | error | GPU memory limit of the job's lease could not be applied (`vram.py`, 8.4) |
| `RRS-H4001` | warning | NVIDIA driver not known to support CUDA 13; using cuda126 |
| `RRS-H4002` | warning | `HSA_OVERRIDE_GFX_VERSION` removed from a job |
| `RRS-H4003` | error | No permission to use the AMD GPU (render and video groups) |
| `RRS-H4004` | warning | GPU architecture not supported by this backend; GPU not used |

**`RRS-J`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-J0001` | error | Job process could not be started |
| `RRS-J0002` | error | Worker didn't register in time |
| `RRS-J0004` | error | Signal not delivered to a job: no such job, the job has ended, no signal named, a `Control` value before the worker registered, or the `Control` call or the `kill` tool failed (`SignalJobResponse.diagnostic`, 4.4) |
| `RRS-J0005` | error | No such job: `job.get` or `job.cancel` named a job id this daemon doesn't know |
| `RRS-J1001` | error | Job killed by a signal |
| `RRS-J1002` | error | Job killed by the kernel's out-of-memory killer |
| `RRS-J1003` | error | Job killed by the node |
| `RRS-J1004` | error | Worker exited with no final record or diagnostic (exit code shown) |
| `RRS-J1005` | error | Worker stopped on an unexpected error: an exception that carries no catalog code, reported by the worker's edge as `diagnostic.reported` before exit 1, with the error's type in the message and its traceback in `stderr.log` only (python layout 7.5) |
| `RRS-J2001` | error | Worker couldn't start (bad launch) |
| `RRS-J2002` | error | Job token rejected |
| `RRS-J2003` | error | Worker protocol version not supported by this node; stopped with a checkpoint |
| `RRS-J3002` | error | Job ended while no node was watching; no final state |
| `RRS-J3003` | error | Job didn't reconnect after a node restart |
| `RRS-J3004` | info | Job lost with the daemon or its node; resubmitted: the note the daemon records when it sends a job again on its own, such as a download whose job ended with `RRS-J3007` or `RRS-J3002` (4.4, M2-19); its text names the daemon or the node, since a standalone node's restart under a running daemon also loses a download |
| `RRS-J3005` | error | Job ran inside the daemon and stopped with it; run it again |
| `RRS-J3006` | error | Another worker is already writing this run's event log; the second job stops before writing anything: refused by the node before spawn, or worker exit 5 (`EXIT_EVENT_LOG_LOCKED`) when the log's lock is held (9.1) |
| `RRS-J3007` | error | Job ran inside the node and stopped with it (a node-native `download` job whose node restarted, 9.1); what it wrote stays on disk, and the same download sent again resumes from its partial file. The daemon sends it again on its own up to 3 times (4.4), and the fix text says so, so a user who sees it after the third try knows to start it again; its plain text names the node, not Rastai, because only the node stopped (#338) |

**`RRS-G`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-G0001` | error | Invalid request |
| `RRS-G0002` | error | Unknown model name |
| `RRS-G0004` | error | Steering preset needs its model on the Inspectable runtime |
| `RRS-G0005` | error | Model not ready (fix `model.load`) |
| `RRS-G0006` | error | The model's node is unreachable (also mid-stream) |
| `RRS-G0007` | error | Tool calls not supported for this model family |
| `RRS-G0009` | error | Generation timed out or stalled |
| `RRS-G0010` | error | Steering preset was made for different weights |
| `RRS-G0011` | error | Inference command (`chat`, `model`, `conversation`, `gateway`, `adapter`) not available yet (L0 stub, ADR-0017) |
| `RRS-G1001` | error | Tokenizer couldn't be loaded |
| `RRS-G1002` | error | Chat template error |
| `RRS-G1003` | error | No tokenizer files for this model |
| `RRS-G1004` | error | Tokenizer mismatch between the gateway and llama-server |
| `RRS-G1005` | error | Prompt longer than the model's context (never truncated) |
| `RRS-G1006` | error | Template can't produce a training mask for this conversation |
| `RRS-G1007` | warning | Two plugins contribute a chat template or tokenizer for this model; neither is used |
| `RRS-G2001` | error | API key missing (fix `adapter.configure`) |
| `RRS-G2002` | error | API provider returned an error (incl. a rejected key) |
| `RRS-G2003` | error | API provider rate limit; wait time shown |
| `RRS-G2004` | error | API connection failed or dropped |
| `RRS-G3002` | error | Llama-server didn't become healthy (out of memory named when its log says so) |
| `RRS-G3003` | error | Llama-server stopped unexpectedly |
| `RRS-G3004` | error | Needs the Inspectable runtime (fix `chat.runtime.set`) |
| `RRS-G3005` | error | Llama-server build hash mismatch |
| `RRS-G3006` | error | Fast runtime busy |
| `RRS-G3007` | error | Malformed event from llama-server |
| `RRS-G3008` | error | No GGUF for the Fast runtime (fix `model.download` of a GGUF, or `checkpoint.export`) |
| `RRS-G3009` | error | No full-precision twin for this GGUF (fix `model.twin.set`) |
| `RRS-G3010` | error | Twin doesn't match the GGUF (family, vocabulary or shapes) |
| `RRS-G4001` | error | Gateway log write failed |

**`RRS-M`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-M0001` | error | A graph node has no implementation; the design is view only |
| `RRS-M0002` | error | Smoke forward shape differs from the inferred shape (compiler bug) |
| `RRS-M0003` | warning | Compiled parameter count differs from live stats (stats bug) |
| `RRS-M0004` | error | Designer command not available yet (L0 stub, ADR-0017) |
| `RRS-M0005` | error | A tied output layer ran before its embedding weight was bound (compiler bug) |
| `RRS-M0601` | error | Graph nodes without Eject or ONNX support |
| `RRS-M0602` | error | ONNX lowering failed for a graph node |
| `RRS-M0603` | warning | ONNX round trip differs beyond tolerance; file kept as unverified |
| `RRS-M0604` | error | Ejected code doesn't reproduce the compiled model, or imports `rastai` |
| `RRS-M1001` | info | No in-house family; the compat runtime can run this model |
| `RRS-M1002` | error | The compat runtime isn't installed in this environment |
| `RRS-M1003` | error | The model needs remote code; refused |
| `RRS-M1004` | error | A model's `config.json` can't be read: not JSON, not an object, larger than its cap, a field its family needs missing, of the wrong kind or out of range, or one setting given twice with two values (a RoPE object's `rope_type` and `type`; for the decoder families, any RoPE value the config writes (`rope_theta`, `rope_local_base_freq`, `partial_rotary_factor`, Llama's top-level `original_max_position_embeddings`, or a key of `rope_scaling` or `rope_parameters`) that transformers 5.17.0, resolving the config, overrides or drops in favour of another value), or a `rope_theta` of null inside a RoPE object |
| `RRS-M1005` | error | A model's `config.json` names a family Rastai has but asks for a variant that family doesn't support (for Gemma 3: the multimodal `gemma3` config, untied embeddings, attention logit softcapping, attention biases, bidirectional attention, another activation, a norm epsilon other than 1e-6, a layer type other than sliding or full, or RoPE scaling other than linear on full layers or any on sliding layers; for either decoder family, in `rope_scaling` or transformers 5's `rope_parameters`, a RoPE kind the family doesn't build or a key that kind doesn't have; a `partial_rotary_factor` other than 1 wherever it is written (top level, `rope_scaling` or `rope_parameters`); for Gemma 3 a `rope_parameters` entry other than `full_attention` and `sliding_attention`, and for Llama a `rope_parameters` holding one object per layer type) |
| `RRS-M2001` | error | Weights not found in the HF cache or the blob store; nothing is downloaded |
| `RRS-M2002` | error | The weights lack tensors the ModelSpec needs |
| `RRS-M2003` | error | The weights hold tensors the ModelSpec doesn't use |
| `RRS-M2004` | error | Tensor shape mismatch |
| `RRS-M2005` | error | Weights exist only in pickle format; refused |
| `RRS-M2006` | error | The sharded weight index (`model.safetensors.index.json`) can't be read: not JSON, the wrong shape, too large, more shards than the reader opens, or a shard name that isn't a plain file name |
| `RRS-M2007` | error | The sharded weight index doesn't match its shard files: a shard it names is missing or can't be opened, a tensor it lists isn't in its shard, or a shard holds a tensor the index doesn't give it. A shard whose own safetensors header is damaged keeps the reader's `RRS-E60xx` code (ADR-0037), not this one |
| `RRS-M2008` | error | A tensor is in two top-level weight files and no weight index says which to use (`model.inspect`, 6.6) |
| `RRS-M2009` | error | The safetensors headers of one model total more than the read limit (256 MiB, `model.inspect`, 6.6) |
| `RRS-M2010` | warning | A download hashed to a model hash that differs from the one `models` holds for that commit, and it reused files from the cache, so the recorded hash is kept; the fix is a download that fetches every file anew, whose hash replaces it (8.2) |
| `RRS-M3001` | error | Non-finite logits in the smoke forward |
| `RRS-M3002` | error | Reference parity outside tolerance |
| `RRS-M3003` | warning | Reference parity skipped; the compat group isn't installed |
| `RRS-M4001` | warning | CUDA graph capture failed; eager decode in use |
| `RRS-M4002` | error | The session reached its maximum length (a full KV cache) |
| `RRS-M5001` | error | Doesn't fit the chosen GPUs |
| `RRS-M5002` | error | One placement unit is larger than any GPU |
| `RRS-M5003` | error | The dtype isn't supported on every chosen GPU |
| `RRS-M5004` | error | Out of memory loading a placement unit on GPU n |

**`RRS-T`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-T0001` | info | Recipe not available on this node (reason attached) |
| `RRS-T0002` | error | Recipe, reward-function or required plugin not installed |
| `RRS-T0003` | error | No usable rows for this recipe |
| `RRS-T0004` | error | No method fits the memory budget |
| `RRS-T0005` | error | Dataset task doesn't match the recipe |
| `RRS-T0006` | error | Training command (`train`, `checkpoint`, `recipe`, `rlhf`, `sweep`, `teach`, `run`) not available yet (L0 stub, ADR-0017) |
| `RRS-T0201` | error | Reward model accuracy below the RLHF gate |
| `RRS-T0202` | warning | Reward model base differs from the policy base (extra VRAM) |
| `RRS-T2001` | error | Checkpoint write failed: disk full; run paused (or failed during preemption) |
| `RRS-T2002` | warning | Checkpoint files don't match their recorded hashes; falling back to an older one |
| `RRS-T2003` | warning | Resuming on a different environment or hardware |
| `RRS-T2004` | error | No complete checkpoint to resume from |
| `RRS-T2005` | error | Checkpoint belongs to a different run (recipe, dataset or base model differ) |
| `RRS-T3001` | error | Non-finite loss or gradients, repeatedly |
| `RRS-T3002` | error | Policy KL above `max_kl`; stopped early |
| `RRS-T4001` | error | No GGUF mapping for this family, or opaque nodes |
| `RRS-T4002` | warning | Dataset license needs confirmation before publishing |
| `RRS-T4003` | warning | Export check failed (tokens or logits differ) |
| `RRS-T4004` | error | HF token can't write this repo |
| `RRS-T4005` | error | HF push failed after retries |
| `RRS-T4006` | warning | No Ollama template for this family; Ollama falls back to the GGUF's chat template |

**`RRS-D`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-D0001` | error | No task matches the columns |
| `RRS-D0002` | error | Data command (`dataset`, `converter`) not available yet (L0 stub, ADR-0017) |
| `RRS-D1001` | error | File format not recognized; no converter (also an image that isn't PNG or JPEG, ADR-0037) |
| `RRS-D1002` | error | More than 1% of rows failed conversion |
| `RRS-D1003` | error | Python converter raised |
| `RRS-D1004` | error | Image larger than the decode limit (encoded bytes or decoded pixels; ADR-0037). A format other than PNG or JPEG is `RRS-D1001`; more than 1% of rows failing to decode is `RRS-D1002`. |
| `RRS-D2001` | info | Exact duplicates dropped (count attached) |
| `RRS-D2002` | warning | Train/test leakage found |
| `RRS-D2003` | warning | Possible PII found |
| `RRS-D3001` | error | Source missing or not readable |
| `RRS-D3002` | error | HF dataset gated or download failed |
| `RRS-D3003` | error | Source changed since the check (hash differs) |
| `RRS-D3005` | error | MySQL source unreachable |
| `RRS-D3006` | error | MySQL login rejected |
| `RRS-D3007` | error | MySQL source refused by the TLS policy (no TLS to a host that isn't loopback or a Unix socket) |
| `RRS-D3008` | error | MySQL query failed |
| `RRS-D3009` | error | MySQL column type has no row in the type-mapping table |
| `RRS-D4001` | error | Run-log format version not supported (new range 4000–4999: run log import) |
| `RRS-D4002` | warning | Corrupt run-log record; that source run skipped |

**`RRS-R`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-R0001` | error | Reward or metric name not found; install the plugin |
| `RRS-R0002` | error | A tool needs network hosts that aren't allowed |
| `RRS-R0003` | warning | Import entry skipped: unsupported transport |
| `RRS-R0004` | warning | Harbor task folder incomplete; task skipped |
| `RRS-R0005` | warning | MCP `env` values not imported; set them as secrets |
| `RRS-R0006` | warning | Harbor task has no prebuilt image; build it and set `environment.image` |
| `RRS-R0007` | error | Agent Gym command (`gym`, `harness`, `sandbox`) not available yet (L0 stub, ADR-0017) |
| `RRS-R1001` | error | Sandbox cap reached |
| `RRS-R1002` | error | No container engine found |
| `RRS-R1003` | error | Container engine API version not supported |
| `RRS-R1004` | error | Sandbox image pull failed |
| `RRS-R1005` | error | Sandbox container exited at start |
| `RRS-R1006` | error | Sandbox time cap reached |
| `RRS-R1007` | error | Container engine can't pause sandboxes |
| `RRS-R1008` | error | Not enough RAM for the requested sandboxes |
| `RRS-R1009` | error | Requested sandboxes exceed the node's sandbox cap |
| `RRS-R1010` | error | Sandbox egress network or proxy unavailable; refusing an open network |
| `RRS-R1011` | error | Permission denied on the container engine socket |
| `RRS-R1012` | info | Sandbox killed by its memory cap |
| `RRS-R1013` | error | Container engine failed during the run, or a container can't be removed |
| `RRS-R2001` | info | Infra failure; rollout retried |
| `RRS-R2002` | warning | Group dropped: too few valid members |
| `RRS-R2003` | error | Too many dropped groups in a row; run failed |
| `RRS-R2004` | warning | Reward code raised an error; rollout excluded |
| `RRS-R2005` | info | Held sandbox released after the hold timeout |
| `RRS-R3001` | error | An MCP tool server failed to start in the sandbox |
| `RRS-R3002` | error | A harness tool isn't offered by its server |
| `RRS-R3003` | warning | A tool server crashed twice in one rollout; rollout excluded |

**`RRS-L`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-L0001` (M4) | error | Replay weights not present (fix `model.download`) |
| `RRS-L0002` (M4) | warning | Weights differ from the conversation's; replay is approximate |
| `RRS-L0003` (M4) | warning | Replay diverged from the logged tokens at token N |
| `RRS-L0004` (M4) | error | Replay file has no readable summary layer |
| `RRS-L0005` (M4) | info | API conversation: pick a local observer model |
| `RRS-L0006` (M4) | error | Incognito conversations are never saved, so replay, export and Prefer are refused |
| `RRS-L0007` (M4) | error | Psychology command not available yet (L0 stub, ADR-0017) |
| `RRS-L1001` (M4) | warning | Live panel overhead above `psychology.overhead_budget_percent` |
| `RRS-L1002` (M4) | error | Tensor request over 64 MiB; pick a smaller range |
| `RRS-L2001` (M4) | error | SAE weights missing (fix `psychology.sae.load`) |
| `RRS-L2002` (M4) | error | SAE doesn't match the model (hook point or width) |
| `RRS-L2003` (M4) | warning | SAE labels stale after fine-tuning (training-evaluation §12.2's `RRS-L2xxx`) |
| `RRS-L2004` (M4) | error | No published SAEs for this model (fix `train.start` recipe `sae`) |
| `RRS-L3001` (M4) | error | Not an intervention point |
| `RRS-L3002` (M4) | error | Expert override on a dense model or an unknown expert |
| `RRS-L3003` (M4) | error | Steering vector size differs from the model |
| `RRS-L3004` (M4) | error | The two branches don't share a prompt |
| `RRS-L4001` (M4) | info | Model diff ran without SAE features (training-evaluation §12.1's `RRS-L4xxx`) |
| `RRS-L4002` (M4) | error | No transcoders for this model (fix `train.start` recipe `sae`, transcoder mode) |
| `RRS-L4003` (M4) | error | Routing stats need an MoE model |

**`RRS-V`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-V0001` (M5) | error | Suite has no tests |
| `RRS-V0003` (M5) | error | Model or checkpoint not found |
| `RRS-V0004` (M5) | error | Evaluation command not available yet (L0 stub, ADR-0017) |
| `RRS-V0101` (M5) | warning | Suite checks generated text only with keyword or regex metrics |
| `RRS-V1001` (M5) | warning | Judge uncalibrated or not configured |
| `RRS-V1002` (M5) | error | Judge agreement below the bar |
| `RRS-V1004` (M5) | error | Judge timed out or gave no parseable verdict |
| `RRS-V2001` (M5) | error | Metric plugin not installed |
| `RRS-V2002` (M5) | error | Sandbox engine unavailable |
| `RRS-V2003` (M5) | info | Test needs logits the model under test can't give (API model) |
| `RRS-V2004` (M5) | warning | Elo comparison graph is disconnected |
| `RRS-V3001` (M5) | warning | Benchmark task uses an unsupported YAML feature, field, `!function` or Jinja; task skipped |

**`RRS-U`**

| Code | Severity | Meaning |
|---|---|---|
| `RRS-U0001` | error | Daemon not reachable |
| `RRS-U0002` | error | Login code rejected or expired |
| `RRS-U0003` | error | Session expired or rejected (signed out) |
| `RRS-U0004` | error | The web app's version differs from the daemon's (reload to update) |
| `RRS-U0005` | info | Live stream fell behind; some tokens' readouts are missing |
| `RRS-U0006` | error | File too large to upload from the browser; open it by path |
| `RRS-U0101` | error | Desktop: bundled `rastai` binary not found |
| `RRS-U0102` | error | Desktop: the daemon failed to start |
| `RRS-U0103` | error | Desktop: launch line from the CLI is invalid |
| `RRS-U0104` | error | Desktop: update check or install failed |
| `RRS-U0105` | error | Desktop: update signature invalid; nothing installed |
| `RRS-U0106` | error | Desktop: the window or webview could not be created |
| `RRS-U1001` | error | WebGL2 unavailable |
| `RRS-U1002` | error | WebGL context lost and could not be restored |
| `RRS-U1003` | error | Renderer self-check drew a blank frame (fix: `--disable-dmabuf`) |
| `RRS-U1004` | error | A panel crashed |
| `RRS-U1005` | error | Too many graph nodes visible; collapse blocks |

Every safetensors file in `fixtures/safetensors/` gives the same verdict and code from Rust and from Python, because Python calls the Rust validator through the wheel. `offset_beyond_64_bits.safetensors` gives `RRS-E6011`.

---

## 11. Configuration

### 11.1 Files and precedence

Lowest to highest. A later layer overrides individual keys, not whole sections.

| Layer | Source |
|---|---|
| defaults | compiled into `rastai-core` (`settings_defaults.rs`), documented in `docs/reference/settings.md` (generated) |
| user | `<config>/settings.json` |
| project | `<project>.rrsproj/settings.json` |
| environment | `RASTAI_<SECTION>__<KEY>`, double underscore for nesting (`RASTAI_DAEMON__PORT=8899` sets `daemon.port`) |
| flags | `--set <section>.<key>=<value>` on any `rastai` command, plus dedicated flags (`--port`, `--headless`, `--data-dir`) |

An environment or `--set` value reads as JSON when it parses as JSON (`8899`, `true`, `[0, 1]`, `null`), else as plain text (`dark`, `/data/hf`); quote a text that would read as JSON (`--set ui.locale='"1"'`). `settings.get` returns each key with the layer it came from. Secrets are never settings; a setting that needs one names a keychain account. A settings file holds only the keys its layer sets, and never `null`: a key whose default is `null` (`inference.sampling.seed`, `storage.quota_bytes`) is unset by leaving it out (`rastai.settings/1`, 5.2).

**The files are the only store** (spec v5.4 §19). User and project settings live in the two `settings.json` files above, keybindings in `<config>/keybindings.json`, and layouts in `<config>/layouts/` or a project's `layouts/`. `rastai.db` has no settings table and keeps no copy.
- **Atomic writes.** `settings.set` (the user or project `settings.json`), `workspace.keybindings.set` (`<config>/keybindings.json`) and `workspace.layout.save` (`<config>/layouts/` or the project's `layouts/`) write through `rastai-store`'s `write_config_file(path, bytes)`: write a temp file in the same folder, fsync it, rename it over the target, fsync the folder. A crash leaves the old file or the new one, never a truncated one.
- **Journaled.** Each change is a command, so `command_journal` records it with its arguments.
- **Hand edits win.** On `settings.get` the daemon checks each file's mtime and re-reads a file that changed, so an edit made outside Rastai shows up without a restart. A file that fails validation is reported with its `RRS-E` diagnostics, and the daemon keeps the values it last read. A file that doesn't parse loads as an empty layer and is never overwritten: writes to it are refused with `RRS-C0009` until it parses.
- **Project-only keys:** `archive.include_conversations` is read only from the project layer.
- **Owner-only keys** (threat model R27): `nodes.ssh_binary`, `plugins.dev_paths`, `sandbox.engine_socket`, `storage.data_dir`, `hf.cache_dir` and `daemon.listen`. Each later decides what the daemon runs or where it reads, writes and listens, so `settings.set` refuses them, and any key under them, to every principal but the owner with `RRS-C1005` (scope shown as owner), at either level and in a dry run, whatever scopes the caller holds.
- **The data policy has one store per layer.** A project's policy is `privacy.data_policy` in its `settings.json`; outside a project the user layer's value applies. `project.json` has no `data_policy` field and `rastai.db` keeps no copy. `check_data_policy` reads the resolved value, and the `RRS-C1009` fix writes that same key with `settings.set` at the project level (or the user level outside a project).
- Resolved views for other crates: `NodeSettings` (`node_settings`), `GatewaySettings` (`gateway_settings`) in `rastai-core`. Workers never read settings files; settings arrive resolved in `arguments_json`.

### 11.2 Top-level keys

| Section | Main keys (defaults) |
|---|---|
| `ui` | `mode` (`advanced` in the prototype), `theme` (`system`; also `light`, `dark`, `high_contrast` (the built-in high-contrast theme), or a plugin theme id from M8), `density` (`comfortable`; also `compact`), `locale`, `reduced_motion`, `colorblind_palette` |
| `daemon` | `port` (47820), `listen` (`127.0.0.1`), `open_browser` (true), `bus_buffer_events` (10000) |
| `gateway` | `enabled` (true), `retention_days` (30), `incognito_default` (false), `redact_pii_on_export` (true), `default_adapter` |
| `inference` | `default_runtime` (`inspectable`), `default_model` (`hf:google/gemma-3-1b-it@main`, M2-21: the First Run's model), `small_model` (`hf:google/gemma-3-270m-it@main`, M2-21: the model the First Run offers on a node with no usable GPU, 6.8), `sampling{temperature 0.7, top_k 64, top_p 0.95, repetition_penalty 1.0, max_tokens 1024, seed null}`, `pin_attention_kernel_for_replay` (true) |
| `psychology` | `live_panel` (false), `overhead_budget_percent` (35: the live panel may cost at most +35% at CUDA-graph speed; shown in the UI, `RRS-L1001` above it, and a nightly GPU test fails above it), `sae_layers_default`, `top_k` (16), `summary_layer_top_k`, `sae_fit_max_fvu_increase` (0.05) |
| `training` | `anchors_default` (true, for SFT and for DPO, where anchors are an SFT term beside the DPO loss), `answer_only_loss` (true), `gradient_checkpointing` (true), `lora{rank 16, alpha 32}`, `checkpoint{keep_last 3, interval_minutes 15, preemption_budget_seconds 25}`, `memory_cap_bytes`, `auto_resume` (true), `rlhf_reward_model_min_accuracy` (0.65) |
| `eval` | `drift_prompt_set`, `run_on_new_checkpoint` (true), `judge_default`, `judge_min_agreement` (M5) (0.8), `judge_min_labels` (M5) (10) |
| `compute` | `default_node` (`local`), `gpu_assignment{chat, training}`, `vram_reserve_bytes`, `sandbox_cap` (8) |
| `nodes` | `heartbeat_seconds` (5), `missed_heartbeats_unreachable` (3), `ssh_binary` (`ssh`) |
| `storage` | `data_dir`, `quota_bytes` (unset: no quota), `gc_interval_hours` (24), `free_space_margin_bytes` (5 GiB), `db_snapshot_days` (L2) (7), `db_snapshot_hour` (L2) (3) |
| `archive` (M11) | `enabled` (false), `connection` (a `MysqlConnection`, 5.2), `objects{target, folder_path, s3{endpoint, bucket, region, prefix}}` (`target` is `folder`; `s3` later), `interval_seconds` (60), `prune_after_days` (unset: local pruning off), `include_conversations` (false; project layer only), `backoff_min_seconds` (5), `backoff_max_seconds` (300), `lag_warning_hours` (24) |
| `hf` | `cache_dir` (HF default), `offline` (false) |
| `plugins` | `dev_paths[]`, `experimental_apis` (false), `sources[]` (Phase 2) |
| `privacy` | `data_policy` (`local-only`; a project sets its own in its `settings.json`; the first refusal's `RRS-C1009` fix sets it in one click), `crash_reports` (false: whether to show the review prompt after a crash; reports are written locally either way and never uploaded), `show_egress_badge` (true) |
| `sandbox` | `engine_socket` (auto: Podman, then Docker), `default_caps{cpu 2, ram_bytes 4 GiB, time_seconds 600, pids_limit 512, disk_bytes 10 GiB}` |
| `logging` | `level` (`info`), `max_file_bytes`, `keep_files` |
| `updates` | `channel` (`stable`), `auto_check` (true) |

---

## 12. Naming and Code Conventions

These apply to every language and every API in the design docs. They restate the owner's style (§29, ADR-0023) and make it concrete.

### 12.1 All languages

- **Constants at the top of each file**, `SCREAMING_SNAKE_CASE`, with a comment when the value came from a measurement (`# 8.3 KB per token measured in the spike`).
- **Readable names:** `embedding_size`, `layer_count`, `head_size`, `vocabulary_size` — never `n_embd`, `n_layer`, `d_k`. Units in names: `_bytes`, `_ms`, `_seconds`, `_count`, `_unix_ms`.
- **Small functions** that do one thing, named verb-first (`load_config`, `check_exact_tiling`).
- **A thin main**: a sequence of calls, no logic.
- **Comments explain why**, not what.
- **Plain data in, plain data out.** Structs, dataclasses, plain JS objects described by a JSDoc `@typedef`. No builder chains, no dependency-injection frameworks, no deep generic hierarchies, no macro or metaprogramming tricks, no type-level tricks, no clever one-liners.
- **Polymorphism is fine** where there are several real implementations: a Rust trait or enum, a Python base class or Protocol, a JS object shape that several modules satisfy (`CommandExecutor`).
- **One error type per crate or package.** It maps to a catalog code at the edge.
- **External libraries are imported in one wrapper module** per owning component (2.5).
- **Formatting is automatic:** rustfmt and clippy for Rust, ruff for Python, prettier for JS, all inside `just check` (M1).
- **Names come from this file.** Code uses only names registered here; `just check` runs `check-names` and `check-schema-diff` (12.6).

### 12.2 Rust

- Crates `rastai-<name>`; modules and files `snake_case`; types `UpperCamelCase` with full words (`VramLease`, not `VL`).
- **Closed sets use an enum and a `match`** (adapters known at compile time, transports, job kinds). **Open sets cross a process boundary** (plugins, providers). Traits are for small sync interfaces with a few implementations.
- No `async fn` in traits behind `dyn`. When an async interface has a few implementations, use an enum:

```rust
pub enum Adapter {
    OpenAi(OpenAiAdapter),
    Anthropic(AnthropicAdapter),
    NodeRuntime(NodeRuntimeAdapter),
    DaemonForward(DaemonForwardAdapter),
}

pub async fn generate(adapter: &Adapter, request: GenerateRequest, sink: &TokenSink) -> Result<GenerateSummary, GatewayError> {
    match adapter {
        Adapter::OpenAi(openai) => openai.generate(request, sink).await,
        Adapter::Anthropic(anthropic) => anthropic.generate(request, sink).await,
        Adapter::NodeRuntime(node) => node.generate(request, sink).await,
        Adapter::DaemonForward(daemon) => daemon.generate(request, sink).await,
    }
}

// The gateway awaits the commit, as the spike did (plan §10 row 20).
pub trait LogSink {
    fn log_request(&self, record: GatewayLogEntry) -> LogCommit;
}
```

- **gRPC handlers are the one async-trait exception.** tonic generates each service as an `#[async_trait]` trait (`rastai_proto::node::v1::node_service_server::NodeService`, ...), and the crate that serves it implements that trait with tonic's re-export, `#[tonic::async_trait]`. No crate depends on `async-trait` itself or declares an async trait of its own (2.5).
- Errors: a hand-written enum per crate (`StoreError`, `GatewayError`, `ArchiveError`) with a `fn code(&self) -> &'static str`. No `anyhow`, no `thiserror`.
- SQLite: one writer thread per database file; callers send a record and await the commit (spike lesson). Readers open their own connections. MySQL (archive only): every write goes through `build_upsert`.
- Streaming HTTP sockets set `TCP_NODELAY` (spike).
- `unsafe` is forbidden unless an ADR allows it for a named file. The only one: `crates/rastai-store/src/disk_space.rs` (ADR-0033). `tools/checks/check-unsafe` enforces the list.
- Workspace lints: `unsafe_code`, `unwrap_used`, `print_stdout`, `dbg_macro` denied; `too_many_lines` warns at 60. `rastai-cli/src/output.rs` is the only file that prints.
- Tests: small unit tests in a `#[cfg(test)] mod tests` at the bottom of the file; larger tests in `crates/<crate>/tests/<topic>.rs`; fuzz targets in `crates/<crate>/fuzz/fuzz_targets/` (12.5).

### 12.3 Python

- Packages `rastai_<name>`; modules `snake_case.py`; classes `UpperCamelCase`; functions `snake_case`.
- Data is `@dataclass` (frozen where possible). Generated document types are dataclasses too. No pydantic, no metaclasses, no decorators that change behavior (except `@dataclass`, `@torch.inference_mode()`, `@torch.no_grad()`).
- Extension points are base classes with a few methods. They are defined in `rastai_plugin` (low in the stack), engines import them from there, and engines find implementations by name in the `rastai_plugin` registry (`PluginRegistry.register(kind, name, implementation)`, `find(kind, name)`).

```python
class Recipe:
    """A training method. The trainer calls these in order: prepare, then training_step per batch."""
    name: str = ""

    def prepare(self, context: TrainingContext) -> None: ...
    def training_step(self, batch: Batch) -> StepResult: ...
    def resume_state(self) -> dict: ...
    def restore_state(self, state: dict) -> None: ...


class Metric:
    """One evaluation metric. Judges, Pass@k, perplexity and drift are all Metrics."""
    name: str = ""

    def prepare(self, context: EvalContext) -> None: ...
    def score(self, case: EvalCase, output: ModelOutput) -> MetricResult: ...


def run_job(job: JobSpec, host: WorkerHost, events: JobEvents, control: JobControl) -> None:
    """Entry point every job kind implements. JobEvents and JobControl are rastai_plugin types,
    so plugin jobs never import rastai_worker (plan §10 row 19)."""
```

- No pickle, ever: no `torch.load`, no `torch.save`, no `pickle` import, no `torch.distributed.checkpoint`, no `.bin` weights. `tools/checks/check-no-pickle` greps for all of them.
- No runtime installs: no `pip`, no `uv pip` from a running process.
- **Never re-implement a Rust-owned check** (2.4 rule 10): safetensors headers, BLAKE3, GGUF bytes and document validation go through `rastai_formats`.
- Type hints on every public function.
- Tests: `python/<package>/tests/test_<module>.py` (pytest); GPU-only tests carry `@pytest.mark.gpu` and live under `tests/gpu/`; tests that need Unix sockets, flock or `setsid` carry `@pytest.mark.posix_only`; seeded mutation tests of in-house parsers carry `@pytest.mark.fuzz` (12.5).

### 12.4 JavaScript (React, JSX, JSDoc)

All hand-written frontend, plugin-UI and SDK code is plain JavaScript ES modules (ADR-0036). The owner reviews every line and doesn't read TypeScript, so there is no TypeScript syntax anywhere outside generated folders.
- **Files:** `.js` for modules, `.jsx` for React components. Packages `@rastai/<name>`; files `kebab-case.js`; React components `UpperCamelCase.jsx`, one component per file; functions `camelCase`; JSDoc type names `UpperCamelCase`. Each package exports its source (`"exports": { ".": "./src/index.js" }`); Vite builds it with esbuild's JSX transform.
- **Types live in short JSDoc comments**: `@typedef` with `@property` lines, `@param`, `@returns`, `@callback` for a function shape. Keep them minimal and readable. No JSDoc type gymnastics: no conditional or mapped types, no long generic templates, no `@template` chains. A function that needs a complicated type is split or takes a plain object instead.
- **Checking:** `just check-js` runs the TypeScript compiler as a checker only, `tsc --noEmit -p jsconfig.json`, with `checkJs` on (settings in `jsconfig.base.json`). It never emits or ships code.
- **Generated code** may be `.d.ts` declarations or JSDoc `@typedef` `.js` modules. It lives in generated folders (`src/generated/`, including `packages/proto/src/generated/`, and `packages/catalog/`), is never hand-edited and isn't part of review. protobuf-es generates with target `js+dts`; connect-es is used from JS. `@rastai/plugin` ships generated declarations so plugin authors' editors complete names.
- Function components and plain functions. Classes only where a browser API demands one (a renderer that owns a WebGL context: `GraphRenderer`, the viz classes).
- **Polymorphism through a shared object shape**, documented with `@typedef`: a `Panel` is any object with `id` and `render`; a `CommandExecutor` is any object with `execute`.
- No global state library: React state and context, plus `@rastai/client` for server state. No domain logic in `apps/web` (2.4 rule 9).
- Generated types are imported, never re-declared. Generated document and command types keep the JSON's `snake_case` fields; protobuf messages use protobuf-es's camelCase; hand-written objects use camelCase.
- **Colors only from theme tokens** (5.6); `check-colors` enforces it.
- Tests: `<file>.test.js` next to the source (vitest; `@vitest/browser` for renderers); `tests/e2e/*.spec.js` (Playwright, axe-core checks).
- Plugin authors may use any language inside their own iframe; the SDK and the templates are JS.
- **Later (Phase 2):** publish built packages to npm and move `PacketStore` and token decoding into a shared package; a reference TUI client in CI; `token.pair` for non-browser clients.

```js
// packages/client/src/command-executor.js

/**
 * Runs one command. DaemonClient and PluginHost both provide it.
 * @callback ExecuteFunction
 * @param {string} commandId
 * @param {object} args
 * @param {ExecuteOptions} [options]
 * @returns {Promise<ExecuteOutcome>}
 */

/**
 * @typedef {object} CommandExecutor
 * @property {ExecuteFunction} execute
 */

// packages/client/src/connection.js
// The credential is a cookie in the browser and a bearer token anywhere else. With the cookie, the client
// also sends the session key from exchangeLoginCode on every request other than GET or HEAD (3.2).
const client = connectToDaemon({ baseUrl: location.origin, credential: { kind: "cookie", sessionKey } });

// packages/client/src/generated/commands.js (generated from the registry; not reviewed)
/**
 * @param {CommandExecutor} executor
 * @param {ModelLoadArgs} args
 * @returns {Promise<ExecuteOutcome>}
 */
export function modelLoad(executor, args) {
  return executor.execute("model.load", args);
}
```

- **`CommandExecutor`** is defined once in `@rastai/client`. `DaemonClient` and `PluginHost` both satisfy it, so a typed wrapper (`modelLoad(executor, args)`) works in the app, in a plugin panel and in a script. `@rastai/plugin` re-exports the wrappers. Plugins get the same wrappers for their own commands from `plugin.codegen`.
- **`connectToDaemon(options)`** takes `credential: {kind: "cookie", sessionKey}` or `{kind: "bearer", token}`. `sessionKey` is the key `exchangeLoginCode` returns; the client keeps it in memory only and sends it as `Rastai-Session-Key` on every cookie request other than `GET` or `HEAD` (3.2, ADR-0034 decision 10). The browser app always uses the cookie; a bearer token is for scripts and future non-browser clients (`token.pair`, Phase 2).

### 12.5 Fixtures and fuzzing

| Folder | Holds |
|---|---|
| `fixtures/safetensors/` | the spike's 33-file corpus (6 valid, 27 malformed) and `expected.json` with each file's verdict and code, written by `tools/fixtures/make_safetensors_corpus.py` |
| `fixtures/documents/<type>/valid/`, `.../invalid/`, `.../v<n>/`, `fixtures/documents/import/invalid/`, `fixtures/documents/content_hashes.json` | one file per case; each invalid file has `<name>.expected.json` listing the expected codes and paths; old versions for migrations; `content_hashes.json` lists every valid file's content hash, which Rust and the wheel are both checked against |
| `fixtures/ops/<op>.json` | one golden file per ModelSpec op: shapes, parameter count, FLOPs (2.4 rule 10) |
| `fixtures/proto-golden/` | golden messages, round-tripped in Rust, JS and Python |
| `fixtures/models/<family>/` | tiny random-weight configs per family (weights generated at test time, never committed), `expected_counts.json` |
| `fixtures/tokenizer/` | the 162-case tokenizer corpus |
| `fixtures/chat-templates/<family>/<case>.json` | rendered-prompt goldens |
| `fixtures/conversations/` | sample exports: ChatGPT, Claude, OpenAI JSONL, ShareGPT |
| `fixtures/event-logs/` | good, torn-tail, corrupt-middle and sequence-gap logs, shared by the Rust reader and the Python writer (15.8) |
| `fixtures/plugins/` | minimal plugins per extension point; from M1-32 one folder per load outcome (`valid/`, `bad-manifest/`, `missing-capability/`, `reserved-id/`, `command-outside-namespace/`, `theme/`, `scope-beyond-grant/`); `fixtures/plugins/iframe-panel/` |
| `fixtures/mysql/type-mapping/` | MySQL ↔ Rastai type mapping goldens, checked by Rust and Python |
| `fixtures/gguf/`, `fixtures/hardware/`, `fixtures/sandbox/`, `fixtures/harness-import/`, `fixtures/harbor/`, `fixtures/sae/`, `fixtures/benchmarks/`, `fixtures/teach_it/`, `fixtures/run-logs/`, `fixtures/projects/`, `fixtures/diagnostics/`, `fixtures/data-dirs/`, `fixtures/mcp/server/`, `fixtures/mcp/e2e/`, `fixtures/hf-server/`, `fixtures/jobs/textcnn_train/job.json` | as their names say (15.8) |
| `fixtures/datasets/` (with `textcnn_tiny.jsonl`, `croissant/`, `images_tiny/`), `fixtures/images/` | datasets; the image decoder's corpus with expected pixels |
| `fixtures/ui/` (`graphs/`, `live-packets/`, `eval/`, `fragments.json`), `fixtures/command-golden/copy-as.json` | UI and renderer fixtures |

**Every in-house parser of untrusted input has a fuzz target** (owner decision 5, ADR-0037): 21 Rust targets, run nightly for 10 minutes each, plus seeded mutation tests for the Python and JavaScript parsers. A new parser lands with its target in the same PR. Each crate's fuzz targets are their own cargo workspace in `crates/<crate>/fuzz/` with a checked-in `Cargo.lock`, so a night's run builds against the same versions as the last; `check-fuzz-locks` (in `just check`) fails when one of those locks no longer matches its manifests, so a PR that changes a fuzzed crate's dependencies refreshes the lock in the same PR.

| Crate | Targets |
|---|---|
| `rastai-formats` | `json_reader`, `read_document`, `safetensors_header`, `semver` (plugin versions, `engines.rastai` and `dependencies` ranges, the shared header's `requires`), `gguf_header`, `zip_reader`, `inflate` (the `miniz_oxide` wrapper), `conversation_import` |
| `rastai-core` | `base32_decode` (ids and node ids arrive in files and requests), `rfc3339_parse` (timestamps in documents) |
| `rastai-store` | `event_frame` (`read_next_frame` never panics or reads past a frame) |
| `rastai-server` | `request_gate` (header parsing), `connect_json` (the six Connect JSON decoders), `bundle_text` (M2: `system.bundle`'s text rules over log and stderr bytes a job or a user could have written, 6.7) |
| `rastai-transport` | `sse_reader` |
| `rastai-mcp` | `jsonrpc_decode` |
| `rastai-node` | `handshake` (M9-E02), `hub_answer` (the Hub's and the CDN's answers: the file list whose names become cache paths, a Content-Range, a redirect's Location, M2-17), `environment_output` (an environment sync's output, printed by processes running downloaded code: uv's stderr lines, the check line, a bounded line read, M2-16) |
| `rastai-archive` | `archived_frame` (frames read back from the archive on restore) |
| `rastai-sandbox` | `connect_request` (the egress proxy's HTTP CONNECT parsing; the bytes come from sandboxed code), `exec_stream` (Docker multiplexed exec frames) |
| `rastai-gateway` | `tool_call_parse` (tool calls parsed from model output) |
| Python (no fuzzing dependency) | seeded mutation tests marked `fuzz`: `rastai_eval` `yaml_subset.py`, the run-log readers (TensorBoard, W&B, Trackio, spool), `rastai_data` CSV and JSONL readers, `rastai_models` `io/weight_files.py` (the sharded weight index, `tests/test_loading.py`), `rastai_models` `loading.py` `read_model_config` and the family config readers (a model's `config.json`, `tests/test_families.py`, run on the Gemma 3 and both Llama tiny configs) |
| JavaScript (no fuzzing dependency) | seeded mutation tests in vitest: `packages/ui/src/markdown/parse-markdown.js` (renders model output), the bridge host's message validation in `packages/plugin` (untrusted plugin iframes; `RRS-P4101`–`P4103`) |

### 12.6 Contract checks and the agent build protocol

Two M1 checks keep the code and this file in step (owner, 2026-10-11). Both run in `just check` and in the `checks` job of `ci.yml`.

**`schemas/names.json`** is the list of names the code really has. `rastai-names-codegen` writes it during `just codegen`; it is checked in, and `check-generated` fails if it is out of date. Each key is read from one source:

| Key | Read from |
|---|---|
| `command_ids` | `rastai_core::commands::COMMANDS` and the `commands[]` of each first-party manifest (`plugins/*/rastai-plugin.json`) |
| `cli_verbs` | `cli_words` of every command id, plus `CLI_MODE_WORDS` and `ALIASES` (both in `rastai-core`'s naming module) |
| `event_types` | `rastai_core::event_types::EVENT_TYPES` (7.3) and the event types each first-party manifest declares (`plugins/*/rastai-plugin.json`; none can yet: 5.5 has no contribution key for event types, so the reader joins with that key's contract PR) |
| `error_codes` | `catalog/errors/*.json` and `plugins/*/catalog/` |
| `tables` | the store's migration files (`rastai-store/src/index/migrations/*.sql`, `vault/migrations/*.sql`), read by `tools/codegen/src/sql_names.rs`; `rastai-store/tests/index_migrations.rs` checks the reader against `PRAGMA table_info` after the real migrations |
| `settings_keys` | the `rastai.settings/1` type description, flattened to `<section>.<key>` (nested objects stop at the key: `training.lora`) |
| `document_schema_ids` | `rastai_formats::describe::describe_all_types()`, document types only (command argument and result types are covered by `command_ids`) |
| `crates`, `js_packages`, `python_packages` | `cargo metadata --no-deps --format-version 1`; the `name` of each `package.json` in the pnpm workspace; the import packages (folders with `__init__.py`) directly inside each Python project folder: every uv workspace member under `python/` (a folder with its `pyproject.toml`, such as `python/rastai_data/`) and every `plugins/*/python/` (the "module names" of the owner's rule are these Python import packages) |

```json
{
  "format_version": 1,
  "command_ids": ["model.load", "eval.test"],
  "cli_verbs": ["model load", "eval test", "serve", "doctor"],
  "event_types": ["job.state_changed"],
  "error_codes": ["RRS-E1003"],
  "tables": { "rastai.db": { "runs": ["run_id", "state"] }, "vault.db": { "conversations": ["conversation_id"] } },
  "settings_keys": ["ui.theme"],
  "document_schema_ids": ["rastai.model/1"],
  "crates": ["rastai-core"],
  "js_packages": ["@rastai/client"],
  "python_packages": ["rastai_worker"]
}
```

**`check-names`** (`tools/checks/check-names`, `just check-names`):
- **Where it reads this file.** Backticked names in fixed places: the first name in the first column of 2.1–2.3 (crates and packages), the schema-id column of 5.2 (ids of the form `rastai.<type>/<n>` only), the first column of the 6.4 tables, the first column of 7.3, the two table-and-columns tables of 8.2 and 8.3 (the first column is the table, the second its columns), the first column of 10.3, the section and key names of 11.2, and section 15. In a list cell, only backticked names outside parentheses and before the first `:`, `;` or full stop (outside backticks and parentheses) count (`archive_state` counts, its values `local`, `archived` don't; the notes after a column list don't). A marker in those notes is prose too: it covers no name and isn't the row's marker, so it can't hide a dropped column. Nor is a marker elsewhere in a list cell: it covers only the name it follows (the 8.2 and 8.3 columns, the 11.2 keys, the 15.1–15.3 names); a marker in any other cell of a row covers the row. `lora{rank 16, alpha 32}` counts as `lora`, so `settings_keys` stops at that depth too. A heading or table that moves so the parser can't find it fails the check, so the parser and this file change together.
- **Code → contracts.** Every name in `names.json` must appear in its place here. A CLI verb matches when it is the words of a registered command id (6.1) or is listed under `CLI_MODE_WORDS` or `ALIASES` in 15.1. A miss fails with the name, its key and the section to add it to.
- **Contracts → code.** Every name in those places must be in `names.json`, unless a milestone marker covers it (`(M<n>)`, `(L2)`, `(Phase 2)`, `(Phase 3)`; conventions at the top). An unmarked missing name fails as stale: remove it, or mark it with the milestone that builds it. The PR that lands a marked name removes its marker (the reviewer's naming lens checks it); a `(L2)`, `(Phase 2)` or `(Phase 3)` tag that describes scope, not build state, may stay on a name that is already in code. In section 15 this direction covers the crate and package names in the first column of 15.1–15.3; the code-level names there (functions, types, files) aren't in `names.json`, and the reviewer agent checks them.
- **Renames** show up as one stale name and one unknown name; the PR fixes both here and adds the old name to 15.11 when any doc used it.
- **Landing.** M1-01 adds the marker to every name not yet in code, taking each milestone from the backlog task that builds it ((M1) included). If `check-names` finds a missing or wrong marker when M1-57 first runs, the fix is a contracts PR before M1-57 merges (plan 4.6), never an allowlist in the check. From then the rule holds on every PR.

**`check-schema-diff`** (`tools/checks/check-schema-diff`, `just check-schema-diff`):
- **What it compares.** `schemas/commands/` and `schemas/events/` in the working tree against the same folders at the merge base with the PR's base branch (`RASTAI_BASE_REF`; `origin/main` when unset), read with `git show`, so it needs the base branch's history but no network; without a merge base it fails and says to fetch it. Each command schema carries `x-rastai-kind`, `x-rastai-stability` and `x-rastai-since-version`. Each event file `schemas/events/<event_type>.json` holds `event_type`, `event_class`, `emitter`, `payload_type`, `x-rastai-stability`, `x-rastai-since-version` and `fields`, the payload's own fields (`name`, `number`, `type`, `repeated`, `optional`; a map is `map<K, V>`, a message or enum its full name) from the `buf build` descriptor set (read by `tools/codegen/src/descriptor_set.rs`). Event files have no schema id, so `schemas/index.json` leaves them out. A folder the merge base doesn't have is an empty baseline, so each of its files in the working tree counts as added and needs its contracts line.
- **Any change needs a contracts change.** An added, removed or changed schema file requires a changed line in the same PR, in this file or in any file under `docs/architecture/contracts-changes/` (where each task's change entry lives), that names the command id, the event type, or its argument, result or payload type. Otherwise the check fails. A contracts-changes file not yet added to git counts with all its lines.
- **Breaking changes.** A removed or renamed field, a changed field type, a newly required field, a removed or renamed command or event type, a changed command `kind`, event class or payload type, and a stability downgrade are breaking. Breaking a `stable` or `deprecated` item fails. A `preview` item may break, with the contracts change.
  - A command's fields are those of its `arguments` and `result`, by path (`result.jobs[].state`), with `$ref`s followed so a shared type's field counts wherever it is used; an enum's values are part of its type, and so is a protobuf JSON field's message, read from the sentence codegen ends its description with (`Protobuf JSON of <message>.`). A required field inside an object that is itself new isn't newly required.
  - An event's fields are compared by name: a changed `number`, `type`, `repeated` or `optional` is a changed type.
  - A downgrade is a move to `preview` (or any word but `stable` and `deprecated`). Deprecating a `stable` item keeps its shape, so `stable` to `deprecated` passes, with the contracts change; so does `deprecated` to `stable` (taking a deprecation back restores the promise and still keeps the shape), while `deprecated` to `preview` fails like any downgrade; removing a `deprecated` item's file fails until retiring commands lands (`RETIRED_COMMANDS`, 6.1).

**Agent build protocol** (owner, 2026-10-11):
1. **Context.** Every build task's agent prompt includes this file, the generated schemas the task touches (`schemas/commands/`, `schemas/events/`, `schemas/names.json`, the document schemas) and the owning layout section named in the task body.
2. **Registered names only.** Agents use only names registered here. A new name follows the two rules at the top of this file: a contract PR first for wire, document and command shapes; the same PR for any other name. Never a name that exists only in code.
3. **Checks before review.** `just check`, including `check-names` and `check-schema-diff`, passes before a PR asks for review.
4. **A separate reviewer agent on every PR**, never the author, with three lenses: naming and schema (every new name is here and in `names.json`, every schema diff matches a contracts change, no hand-written twin of a generated type, 2.4 rule 3), style (section 12) and tests.
5. **Closing.** A task or issue closes only after independent verification: `just check` (including both checks) passes locally, which the pre-push hook (`tools/hooks/pre-push`) enforces, and a reviewer agent that isn't the author runs `just check` on a fresh clone of the exact PR head and confirms each acceptance criterion against the code and command output, with that evidence posted as the closing comment (plan 3.6; `CONTRIBUTING.md`). GitHub CI is manual-only while the repository is private (owner decision of 2026-10-11, PROC-01); macOS and Windows are re-checked when CI returns.

---

## 13. Glossary

| Term | Meaning |
|---|---|
| **ModelSpec** | The JSON graph (`.rrsmodel`, `rastai.model/1`) that describes a model. The in-house compiler turns it into PyTorch modules; that compiled model *is* the Inspectable runtime. |
| **Graph node** | A node in a ModelSpec graph. Always written "graph node" where "node" could mean a machine. |
| **Node** | A machine running the node agent (embedded in the daemon or `rastai node serve`). |
| **Daemon** | `rastai serve`: the control plane with the API, gateway, store and plugin host. |
| **Job** | One supervised process (or node-native task) on a node, with a kind and a state. |
| **Run** | A unit of work with a run record and an event log; one or more jobs belong to it. |
| **Run record** | `run.json`: everything needed to reproduce a run (§26). |
| **Hardware fingerprint** | Environment hash, GPUs, driver, dtype, quantization, attention kernel, seed. In every run record and replay. |
| **Observation point** | A named output of a graph node that readouts, steering and ablation attach to (`blocks.3.residual_out`). |
| **Readout** | A computation on observation points: logit lens, attention, entropy, SAE features. |
| **Logit lens** | Unembedding each layer's residual stream to see what the model "would say" there. **Fused logit lens:** the last row is the model's own output, so the unembedding is read once (spike). |
| **Live packet** | The per-token summary streamed to the live panel (~8.3 KB; spike). |
| **Summary layer** | The per-token entropy, top-k lens and top-k features stored in every `.rrsreplay`, so it opens without the model. |
| **Replay** | Recomputing a conversation's full view from its token IDs with one forward pass. |
| **Replay twin** | The full-precision weights used to inspect a quantized Fast-runtime model, labeled with fidelity ("approximate: Q4 → bf16"). |
| **Fidelity** | `exact`, `approximate` (twin, retokenized text) or `proxy` (API chat replayed through a local observer model). |
| **Inspectable runtime** | Rastai's own runtime (compiled ModelSpec); every layer observable. |
| **Fast runtime** | A managed external engine: `llama-server` in the prototype. A managed vLLM engine comes after the prototype; an external vLLM is reached as an OpenAI-compatible API adapter. |
| **Compat runtime** | HF `transformers` for unsupported architectures; Psychology only at the opaque node's edges. |
| **Opaque node** | An imported part Rastai can't map: shapes known, internals sealed, observable at its edges. |
| **Family** | A mapping from an HF `config.json` and weight names to ModelSpec blocks (Gemma 3, Llama, ...). |
| **Parity suite** | Per-family test: logits match HF within tolerance in fp32 and bf16, skipping template-forced positions. |
| **Template-forced position** | A position whose next token the chat template forces; the model's guess there is noise (spike). |
| **Static decode step** | One decode step with fixed shapes, captured once as a CUDA graph and replayed (spike). |
| **Session** | A generation context (KV cache) in a serve job; branches fork sessions. |
| **Branch** | An alternative continuation from a rewind point. **Prefer this branch** saves a pair as DPO or SFT data. |
| **Intervention** | Steering vector, concept boost, head ablation, feature edit or expert override applied during generation. |
| **Steering preset** | A saved intervention set, servable through the gateway or distillable into a LoRA. |
| **SAE** | Sparse autoencoder over an observation point; its features get labels. **SAE fit check:** reconstruction quality after fine-tuning; labels marked stale below a threshold. |
| **Model diff** | Base vs checkpoint: feature frequencies, lens shifts, routing shifts, eval deltas. |
| **Teach it** | The one-button loop: preferred branches/SFT targets + anchors → LoRA → Verify. The First Run default model is 1B, and offline analyses keep it too; if a job's lease pauses chat, the UI says so plainly. Read-only CUDA IPC sharing of the frozen base is on M5's completion list behind a measurement gate. |
| **Anchor** | The base model's own answer to an unrelated question, mixed into training to stop drift (cut drift 83–87%; spike). |
| **Drift** | KL from the base model on a fixed general prompt set. The default model-diff metric. |
| **Verify** | The last loop stage: behavior tests + drift + model diff. |
| **Suite / test** | An `.rrseval` file / one input, expectation and pass threshold in it. |
| **Judge** | A model grading answers against a rubric; checked against hand labels before it is trusted. |
| **Pass@k** | Unbiased estimate that at least one of k samples passes. |
| **Elo** | Ratings from pairwise preferences, fit with Bradley-Terry, shown with bootstrap CIs. |
| **Bits per byte** | Perplexity normalized by bytes so it compares across tokenizers. |
| **Recipe** | A training method plugin on the trainer (SFT, DPO, GRPO, GSPO, RM, PPO, ...). |
| **Resume contract** | Weights, optimizer state, RNG state and dataloader position, all without pickle. |
| **Preemption** | SIGTERM (`TERMINATE`, or the OS) → checkpoint → exit 75 → run `preempted`; resumes on relaunch. |
| **Converter** | A data-format plugin: declarative file or Python fallback. |
| **Harness** | System prompt, tools, environment, reward and tasks for an agent (`.rrsharness`). |
| **Rollout / group** | One agent episode / the set of rollouts whose rewards form GRPO advantages. |
| **Sandbox** | A container for one rollout or sample, created by the sandbox manager. |
| **Live peek / step mode** | Read-only stream of an agent's steps / pausing one sandbox and removing it from the batch. |
| **VRAM lease** | A node-granted reservation of GPU memory: `evictable` (interactive) or `pinned` (training). |
| **Environment** | A uv-managed Python environment per backend (`cuda13`, `rocm`, ...), pinned by lockfile. |
| **Adapter** | A gateway backend: third-party API, OpenAI-compatible endpoint, or a node runtime. |
| **Compute target** | Where work runs: local, SSH box, provider. **Provider:** a plugin process that provisions machines (Phase 3). |
| **Pairing** | Exchanging and pinning daemon and node Ed25519 keys (SSH now, codes in Phase 2). |
| **Command** | An action with an id, typed arguments, scope and principal; the source of every UI, CLI and MCP surface. |
| **Principal** | Who is acting: owner, token, plugin or node. |
| **Scope** | A permission group a principal holds (section 6.3). |
| **Durable / ephemeral event** | Must be delivered and indexed / may be dropped (tokens, packets, progress). |
| **Bus sequence** | The daemon-wide event number UIs resume from. |
| **Artifact** | A produced file tracked in the artifact catalog with its home node and copies. |
| **Blob** | A file in the blob store, named by its BLAKE3 hash. |
| **Lineage** | Links replay → pair → dataset → run → checkpoint → diff. |
| **Section / panel** | A top-level area of the app / a dockable view inside one. |
| **First-party plugin** | Psychology and Evaluation: built by us on the public API only, preinstalled from `<install prefix>/share/rastai/plugins/`. |
| **Extension point** | A named place plugins contribute to (metric, recipe, lens, ...), versioned as a capability (`designer.node@1`). |
| **Capability (plugin)** | A versioned host feature a plugin requires. **Capability flag (node):** a feature a node announces in the handshake. |
| **Trust prompt** | The install dialog listing a plugin's permissions. |
| **Data policy** | Per project: `local-only`, `trusted-remote`, `any`; the setting `privacy.data_policy` in the project's `settings.json` (11.1). |
| **Diagnostic** | A coded, located message with severity and fix (section 10). |
| **Catalog** | The one source of error codes and term definitions for UI, docs and plugin authors. |
| **Basic / Advanced** | The global UI depth setting, overridable per panel. |
| **Eject** | Export a design as plain PyTorch source + safetensors with no rastai import. |
| **Architecture map** | An imported model shown as an editable ModelSpec graph; Psychology navigates through it. |
| **Input map** | Ranges of the input, each with its own encoder, combined by a **fusion** graph node. |
| **Chain driver** | The daemon component that sequences Teach it, RLHF and sweep runs, one Python job per step, and is the one writer of a chain run's log. |
| **Long-term archive** | The optional MySQL or MariaDB database (plus a blob target) each daemon replicates to one way, for long-term storage (8.7). Not a live store. |
| **Source id** | `daemon_<base32 of the daemon key>`: which daemon wrote an archive row. |
| **Prune** | Freeing local space for a run the archive acknowledged and verified, leaving a stub that restores on open. Never a delete. |
| **Tombstone** | The archive's record that a run was deleted; `archive.purge` removes the rows physically. |
| **Outbox** | `vault_changes`: the vault rows waiting to reach the archive, written in the same transaction as the change. |
| **Theme token** | A named design value (color role, font, spacing, motion, focus ring, elevation) exposed as a `--rr-*` CSS variable (5.6). |
| **Locked token** | A `--rr-locked-*` color for security UI (egress badge, trust prompt, permission list, signed-out screen, severities) that no theme can change. |
| **Stability** | `preview`, `stable` or `deprecated` on a command or event type; everything is `preview` until Phase 2. |
| **Names registry** | `schemas/names.json`: the names the code really has, generated by `rastai-names-codegen` and compared with this file by `check-names` (12.6). |
| **Milestone marker** | `(M<n>)`, `(L2)`, `(Phase 2)` or `(Phase 3)` after a name, in its row or in its heading: the name is designed but not built yet, so `check-names` doesn't expect it in the code. |
| **CommandExecutor** | The JS object shape with `execute(commandId, args, options)` that `DaemonClient` and `PluginHost` both satisfy; typed command wrappers take it. |
| **Origin-bound session** | A session cookie valid only for requests from the origin that redeemed its login code. |
| **JSDoc** | Type comments in plain JavaScript (`@typedef`, `@param`, `@returns`), checked at dev time by `tsc --noEmit` in checkJs mode. |
| **MoE / MLA / ALiBi / AttnRes** | Mixture of experts / multi-head latent attention / attention with linear biases / attention residuals (experimental depth attention). |

---


## 14. Open Questions

Each has the default to use until the owner decides. Docs and code follow the default. Row numbers are stable; decided rows are removed, not renumbered.

**Decided on 2026-10-10 and removed:** row 1 (§27 additions: approved, 2.5), row 2 (logging: the in-house JSON-lines logger in `rastai-diag`, spec v5.4 §25), row 3 (generated Python types: dataclasses, §20), row 4 (JSON Schema from hand-written `describe_<type>()` tables, with the `schemars` rule in 5.4), row 6 (network-off enforcement: 8.8), row 12 (Evaluation lives in `plugins/evaluation/`, spec v5.4 §29), row 15 (pnpm, dev tooling), row 16 (settings live only in files, spec v5.4 §19).

**Decided on 2026-10-13 and removed:** row 24 (a second window gets the session key: the opener hands it over by `postMessage` after the owner approves a locked prompt, and the key never goes into a URL; ADR-0039).

**Decided on 2026-10-15 and removed:** row 7 (the encrypted secret file: ring's ChaCha20-Poly1305 AEAD from one wrapper file in `rastai-server`, its key a 0600 file `<config>/auth/secrets.key`; owner decision on issue #74, 8.5 and control-plane layout 8.3).

| # | Question | Recommended default |
|---|---|---|
| 5 | **"Nodes always dial out" (§22) vs SSH**, where the daemon starts the SSH session. | Under SSH the daemon dials, and one SSH session carries both directions (`-L` to `NodeService`, `-R` to `NodeHubService`). With iroh (Phase 2) the node dials; the same two services run over the QUIC connection. |
| 8 | **Schema URL domain** (`schemas.<domain>`) and the desktop app id. | `schemas.rastai.dev` once the domain is claimed (§34); app id `dev.rastai.studio` until then. Until Phase 2 the URLs aren't served; the files exist in `schemas/`. |
| 9 | **Default daemon port.** | `47820`, falling back to the next free port in `47820–47829`; the chosen port is written to `<runtime>/daemon.port`. |
| 10 | **ROCm environments per GPU architecture** (§22). | One `rocm` environment while there is one card; add `rocm-<gfx arch>` ids only if wheels differ per arch. Decide when the owner's discrete RDNA3+ card arrives, before M10's AMD parity gate. |
| 11 | **Live-packet transport size.** Connect binary over HTTP/1.1 streaming. | Use it as is (8.3 KB × ~150 tok/s ≈ 1.3 MB/s). Move the live stream to a WebSocket only if the nightly `live-stream-jitter` measurement in WebKitGTK shows p95 inter-arrival jitter above one frame (16 ms). |
| 13 | **Remote full-tensor zoom** on slow links. | `FetchTensor` streams chunks on demand with a per-request size cap (64 MiB); larger requests return `RRS-L1002` with a suggestion to recompute on the node. |
| 14 | **Third-party plugin ids** collide without a registry (Phase 1). | Local installs reject an id already installed; reserved core areas (6.1) are rejected always (`RRS-P0002`). The Phase 2 registry assigns ids. |
| 17 | **Archive rows with no project** (daemon-level runs, the command journal) under the data policy. | Follow the user-level `privacy.data_policy`; with the default `local-only` they stay local until the owner changes it (8.7). |
| 18 | **MariaDB version in the archive CI matrix** (M11-E07). | The current MariaDB LTS (11.4) beside MySQL 8.4 and 9.7, plus MinIO for the S3 target. |
| 25 | **Can a preempted run be abandoned without a resume** (preempted → cancelled, 9.5)? A preempted run whose user doesn't want it resumed has no way to say so. | Not yet: `preempted` stays an ended but resumable state whose only exit is `resuming`, like `failed` and `cancelled`; the run list shows it as resumable. Decided when `train.resume` and the run views land (M5). |

**Gaps left to the tasks that build them** (owner, 2026-10-11). Each is small and is settled in its owning task's contract PR, not now. Each owning task lists its gap in its backlog body so it isn't lost. Until then `check-names` needs the milestone marker on any draft name below.

| # | Gap | Owning task | Until the task settles it |
|---|---|---|---|
| 19 | **`GetSecretRequest` and `GetSecretResponse` fields, and the environment variable that hands a job its secret.** | M5-E07 (data import) | The draft in 4.9 (`purpose`, `job_id` → `value`, `expires_unix_ms`, `Diagnostic`) and `RASTAI_SOURCE_SECRET` (15.9). M2-12 writes the fields M2 uses (`purpose`, `job_id` → `value`, `expires_unix_ms`, `Diagnostic`) for `hf_download` (plan §12 question 15). M2-12 has landed that subset in `node_hub_service.proto`; the `mysql:` purpose and the environment variable are still M5-E07's. M5-E07 adds the `mysql:<connection_name>` purpose and `RASTAI_SOURCE_SECRET`, and closes the gap. |
| 20 | **The environment variables that give the archive tests their CI services** (MySQL 8.4 and 9.7, MariaDB, MinIO). | M11-E07 | The draft `RASTAI_TEST_MYSQL_URL`, `RASTAI_TEST_MARIADB_URL`, `RASTAI_TEST_S3_URL` (15.9); the archive tests skip when they are unset. |
| 21 | **MySQL source error codes** beyond those already assigned. | M5-E07 | `RRS-D3005`–`D3009` (10.3); new MySQL source failures take the next free numbers in `RRS-D3xxx`. |
| 22 | **The Designer's layer-4 warning "parameters exceed dataset tokens"** (from-scratch objectives): confirm that layer 4 emits `RRS-E3003` and settle its message and fix text. | M6-E02 (live stats) | `RRS-E3003` (10.3) is the draft; the designer-gym-remote flow's open question 13 is stale. |
| 23 | **`ConversationDeleteResult` has no field that says "queued for the archive"** (6.5). | M11-E03 | The archive copy is listed in `removed[]` as an item of kind `archive` once its outbox row commits; `archive.status` counts it in `pending_outbox_rows`. |
| 26 | **The secret stores once the OS keychain is wired in** (8.5): which copy wins when both the keychain and `secrets.enc` hold a name (today the keychain's, so a token rotated while the keychain wasn't answering reverts once it answers), how `secret.list` enumerates the keychain's names (`keyring` has no list call: probe the known accounts of 8.5, or keep an index), moving the file's secrets into the keychain, and three cases that arise only with a real keychain: (a) `secret.set` whose keychain write is done but whose removal of the file's copy is refused because the file is `RRS-S4005` or `RRS-S4006` (succeed with a warning, or fail after writing?); (b) `secret.delete` in the same state, with the keychain's copy removed and the file refused; (c) `secret.list` with a refusing keychain, where `RRS-S4002`'s message needs a `{name}` that a list doesn't have. | follow-up #322 (the keychain, after M2-18) | The keychain is not wired in (the production keychain answers "unavailable"), so only `secrets.enc` holds secrets and none of these cases arises; the store logic is built and tested against a fake keychain with the keychain's copy first. |
| 27 | **Who may cancel a download or an environment install** (M2-19). `job.cancel`'s row scope is `training` (6.4), checked before the starting command's scope, so a token holding `inference.manage` (or `system.admin`) without `training` can't cancel the `model.download` (or `system.env.install`) it started. | owner | The row scope stays `training`, exactly as on main; changing it is a scope-table decision for the owner, not made in M2-19. The starting-command map gains `download` → `model.download` (6.4), and `daemon_task` keeps `system.admin`, which matches `system.env.install`. The owner's session holds every scope, so the First Run is unaffected. |
| 28 | **Where a job with no `run.json` keeps its spec** (M2-19). Chosen: `runs/<run_id>/job_spec.json` (4.4, 8.4). The alternative is a `spec_json` column on `jobs`. | owner | The file, as written: the launch already reads a job's spec from a file in its run folder (`run.json`), so a download keeps the same path, and 8.4 lists the folder. The file also survives an index rebuild, which reads it to restore the download's row (8.2); a column would be lost with the index. A later kind with no run record uses the same file. |
| 29 | **The self-test's numbers and its lease** (4.4, M2-20). Flow 1.6 gives the tolerances but no formula and no check for the forward pass; spike 05 measured installs only. Also whether the self-test takes a VRAM lease once leases exist. | M2-20 nightly GPU run; M3 leases | Relative error max abs(C − ref) / max abs(ref) against float64 on the CPU; the forward compared with CPU float32 logits at the float32 tolerance 1e-4 (the other choice was spike 01's absolute logit limit 5e-3, `FP32_MAX_ABS_LOGIT_DIFF_LIMIT`, from a different test; the design review measured about 200x margin on the CPU); no lease in M2. Changed only on what the nightly 5080 and 3090 runs show. |
| 30 | **Who starts the automatic self-test, and when** (4.4). Flow 1.2 says the node runs `system.doctor` on its own. | M2-20 | The daemon submits it once per connection, once the node is ready for launches, when the profile lists a detected GPU without a verdict, because only the daemon makes jobs and runs; a node whose GPUs all have verdicts, and a CPU-only node, are tested only when asked. Bound: after an automatic run ends `failed` or `cancelled`, none is submitted for that node until the daemon restarts, so a hang costs one run per daemon start (the other choice: a back-off per connection). |
| 31 | **What later tasks add to the self-test and the bundle** (4.1, 4.4, 6.7). | M3, M5, M9 | `run.json`'s `hardware_fingerprint` of a train run is filled by the task that first records it (4.1's sources apply; M2-19's merged contract doesn't record it); the decode-capture check joins with `StaticDecoder` (M3); where a GPU's dtypes it can't run (`bfloat16`, `float16`, left out of the check, 4.4) are recorded, which no `SelfTestVerdict` or `HardwareProfile` field holds today, is M3's, which first picks a dtype for a GPU job; the capability matrix that the python layout's `capability.py` has the doctor job record (`rastai_train.recipe_availability`, read by `recipe.list`) is M5's and not part of the M2 job; the output of a failed environment check (`RRS-H2003`) is kept nowhere, so the bundle can't include it until a task stores it; the compatibility-matrix row joins the bundle with `release.json` (M9). |
| 32 | **What "every HardwareFingerprint field is filled on CPU" means** (4.1; plan M2-20 test). | owner | Read as "every field holds what its source gives": the three fields with no source on a CPU-only machine (`gpus`, `driver_version`, `backend_version`) stay empty, the proto's "none", and the test asserts every CPU-sourced field non-empty. The other reading puts a sentinel word in the empty fields. |
| 33 | **No fresh detection when `system.doctor` runs** (6.7). Flow 1.6 had "GetHardware with a fresh detection". | owner | Detection stays at node start; a GPU added since needs a node restart, because a detection mid-session would change the profile under running jobs. |
| 34 | **`system.bundle` is sync, and a lease limit that can't be applied fails the job** (6.7, 8.4). | owner | Sync, so the result names the real size and no `daemon_task` is needed (the other choice: keep it a job). `RRS-H3008` fails closed, because spec 22 enforces memory limits per process (the other choice: a warning, and the job runs without its limit). |
| 35 | **Directory-relative opens** (6.7). `openat`, `linkat`, `O_NOFOLLOW` and `O_NONBLOCK` would close the races between checking a path and opening or creating a file there. std has none of them, so each needs either `unsafe` beyond ADR-0033's one call or a new dependency. | owner | Directory-relative opens are not used. The bundle opens with std only, as `secrets_file.rs` does (M2-18): `symlink_metadata` says regular file before the open, the handle says regular file after it, and device and inode match. The race left, a same-user program swapping a file, a FIFO or the folder between the check and the open or create, is accepted (threat model assumption 1). No dependency change: `libc` stays the one `statvfs` call. |

---

## 15. Names Folded In From the Layout and Flow Docs

**Status: accepted** (owner, 2026-10-11). The names v1.1 introduced here are the project's names, not provisional ones.

The layout and flow docs, and plan §11, proposed these names in "New names" sections, which are now gone (M1-01). Each name is owned by the component in its row; the layout doc for that component explains it. A name not listed here or in sections 1–13 doesn't exist yet. `check-names` compares this section and the tables of sections 2.1–2.3, 5.2, 6, 7, 8, 10 and 11 with the generated `schemas/names.json` in both directions; a name here that the code doesn't have yet needs a milestone marker (12.6).

### 15.1 Rust names by crate

| Crate | Names |
|---|---|
| `rastai-diag` | `Diagnostic`, `Severity`, `diagnostic`, `diagnostic_at`, `has_errors`; `DiagnosticPath`, `format_path`, `parse_path` (the 4.1 path grammar); `CatalogEntry`, `find_entry`, `fill_placeholders`, `CATALOG` (`generated/catalog_table.rs`), `TermEntry`, `find_term`, `TERMS` (`generated/terms_table.rs`); `RuntimeCatalog` (M8), `PluginCatalogEntry` (M8), `add_plugin_catalog` (M8), `remove_plugin_catalog` (M8), `plugin_diagnostic` (M8) (third-party `PLG-` codes, built with the plugin host, layout 3.7); `render_text`, `render_text_with_title`, `RenderStyle` (`Plain`, `Color`), `render_basic`, `render_basic_with_text` (the `_with_` pair renders a code the compiled catalog doesn't hold), `render_json`; `init_logger`, `LoggerSettings`, `LogLevel`, `log_info`, `log_warn`, `log_error`, `log_diagnostic` (the JSON-lines logger) |
| `rastai-formats` | byte access: `ByteSource`, `SliceSource`, `FileSource`, `ByteSink`, `VecSink`, `FileSink`, `read_all_bytes` (reads a whole source after checking `ImportLimits`). Errors: `FormatsError` (the crate's one error enum, 12.2). JSON core: `read_json`, `ParsedJson`, `PositionMap`, `TextPosition`, `position_of`, `find_position` (the nearest recorded parent's position), `escape_pointer_token`, `join_pointer`, `lookup_pointer`, `canonical_json` (the content-hash input, 5.1), `pretty_json` (the stable writer for files on disk). Semver: `Version`, `parse_version`, `compare_versions`, `version_matches`. Four-layer API: `ImportLimits`, `ReadOutcome`, `read_document`, `Document`, `EnvironmentFacts`, `check_environment`, `write_document` (a typed document as its file's bytes: `content_hash` filled in, the stable pretty form), `document_content_hash` (a typed document's hash, 5.1, its defaulted fields counted); `check_document` and `CheckedDocument` (layers 1 and 2 and the migration chain over a given table of document types, before a typed struct is built, with the `positions` layer 3 reports at; `read_document` passes the built-in table, tests their own), `check_requirements` (layer 4 for a header's `requires`), `read_raw_json` and `syntax_diagnostic` (layer 1), `identify_document_type`, `structure_description` and `check_structure` (layer 2). Document types: `DocumentType` (a row: `type_name`, `schema_version`, `file_extensions`, `description_name`), `DOCUMENT_TYPES`, `find_document_type`, `document_type_for_file`, `document_header`, `document_header_mut`. Shared header (5.1): `SharedHeader`, `describe_shared_header`, `header_fields` (every document's description starts with them), `SHARED_HEADER_TYPE_NAME`, `TYPE_KEY`, `SCHEMA_VERSION_KEY`. Migrations: `MigrationStep`, `MIGRATION_STEPS` (`migrate/chain_table.rs`, empty until a v2 exists), `find_step`, `migrate_to_current`, `MigrationInput`, `MigrationResult`. Types: `DatasetSpec` (M5), `ConverterDocument` (M5), `EvalResult` (M5), `ModelDiffReport` (M4), `SaeFitCheckReport` (M4), `MysqlConnection` (M5), `InterventionSet` (M4), `SteeringPreset` (M4), `ConversationMessage` (M3); `check_connection_tls` (M5) (the one TLS rule for `MysqlConnection`, used by the MySQL reader through the wheel, by `rastai-archive` and by the `archive.configure` handler). Step-1 documents (`documents/`; each file's `describe_<file>_types()` returns the document and its parts for `describe_all_types`): `RunRecord`, `RunKind`, `RunRecipe`, `RunBaseModel`, `RunChain`, `RunChainStep`, `RunSource`, `describe_run_record_types`; `ResumeState`, `ResumeDataloader`, `describe_resume_types`; `SettingsDocument` with one type per section and nested object, `SettingsUi`, `SettingsDaemon`, `SettingsGateway`, `SettingsInference`, `SettingsSampling`, `SettingsPsychology`, `SettingsTraining`, `SettingsLora`, `SettingsCheckpoint`, `SettingsEval`, `SettingsCompute`, `SettingsGpuAssignment`, `SettingsNodes`, `SettingsStorage`, `SettingsHf`, `SettingsPlugins`, `SettingsPrivacy`, `SettingsSandbox`, `SettingsSandboxCaps`, `SettingsLogging`, `SettingsUpdates`, the enums `UiModeSetting`, `DensitySetting`, `RuntimeSetting`, `DataPolicySetting`, `LogLevelSetting`, and `describe_settings_types`; `Project`, `PROJECT_FILE`, `PROJECT_FOLDERS`, `describe_project_types`; `LockFile`, `LockEnvironment`, `LockedPlugin`, `LockedModel`, `describe_lock_types`; `PluginManifest`, `PluginEngines`, `PluginContributions`, `CommandContribution`, `SectionContribution`, `PanelContribution`, `SettingsPageContribution`, `ThemeContribution`, `EventHandlerContribution`, `UntypedContribution`, `PluginUi`, `PluginUiKind`, `PluginPython`, `PluginProvider`, `PluginCommandKind`, `PanelPlacement`, `describe_plugin_manifest_types`; `ThemeDocument`, `ThemeBase`, `ThemeColors`, `ThemeTypography`, `ThemeFontWeights`, `ThemeFontSizes`, `ThemeLineHeights`, `ThemeDensity`, `ThemeSpacing`, `ThemeRadius`, `ThemeMotion`, `ThemeFocusRing`, `ThemeElevation`, `COLOR_ROLES` (the 41 role keys of 5.6, in order), `set_colors`, `describe_theme_types`; the ModelSpec (`documents/model.rs`, M1-18, M2-01 for `blocks`, `block_ref`, `repeat`): `ModelSpec`, `ModelGraph`, `GraphNode`, `GraphEdge`, `InputRange`, `InputSpan`, `OutputHead`, `Objective`, `ModelDefaults`, `WeightsSource`, the enums `TrainMode`, `ObjectiveKind`, `ModelDtype`, and `describe_model_types`; its op vocabulary (`documents/model_ops.rs`, 5.3): `MODEL_OPS` (every op of 5.3), `RECURRENT_OP` (`rnn`, the one op a loop may pass through), `OPS_WITH_SHAPES` (the ops with attributes, shape rules and a `fixtures/ops/` golden), `MANY_INPUTS_OP` (`concat`), `TWO_INPUTS_OP` (`residual_add`, the one op with two fixed inputs), `fixed_input_count` (an op's fixed number of inputs, 1 unless it is `TWO_INPUTS_OP`), `OpAttributes` (a node's attributes as its op's typed struct), `EmbeddingAttributes`, `RmsNormAttributes`, `LayerNormAttributes`, `AttentionAttributes`, `AttentionVariant`, `RopeSettings`, `RopeScaling` (its `NoScaling` variant is serde's `none`), `FeedForwardAttributes`, `FeedForwardVariant`, `ResidualAddAttributes`, `UnembedAttributes`, `Conv1dAttributes`, `PoolAttributes`, `PoolMode`, `LinearAttributes`, `DropoutAttributes`, `ActivationAttributes`, `ActivationFunction`, `ConcatAttributes`, `ClassifierHeadAttributes`, `AttributeProblem`, `op_attributes_name`, `op_attributes_from_value`, `op_attribute_problems`, `describe_model_op_types`; each type's name constant, `RUN_RECORD_TYPE_NAME`, `RESUME_TYPE_NAME`, `SETTINGS_TYPE_NAME`, `PROJECT_TYPE_NAME`, `LOCK_TYPE_NAME`, `PLUGIN_MANIFEST_TYPE_NAME`, `THEME_TYPE_NAME` (`rastai.theme`) and `MODEL_TYPE_NAME` (`rastai.model`); `document_from_value` (the typed `Document` for a value layers 1 and 2 passed). Layer 3 (`validate/meaning/`): `check_meaning`, `MeaningSource` (the file name and positions a finding is reported at), `meaning_diagnostic`, `shown_value` (a value as a finding shows it, `(blank)` when empty), `check_plugin_manifest`, `check_project`, `check_theme`, `is_hex_color`; for a ModelSpec, `check_model` (`model_graph.rs`: references, ids, attributes, input connections, loops), `check_blocks` (`model_blocks.rs`: block instances, block bodies and their edges, loops and output; `BLOCK_OP`, the block op's name), `check_attributes` and `check_loops` (`model_graph.rs`: one node's attributes against its op, and the loop search that block bodies share) and the shape walk of `model_shapes.rs`: `check_model_shapes`, `ShapeWalk`, `InputSource`, `infer_op_output_shapes` (one op's rule, which `tests/op_shapes.rs` checks against `fixtures/ops/`), `ShapeProblem`, `shape_text`; the id rules of 6.1, which rastai-core's `check_command_id` and scope parsing call: `is_id_segment`, `is_plugin_id`, `is_command_id`, `is_core_area`, `CORE_AREAS`, `EXPECTED_PLUGIN_ID_FORM` (the expected form both report). Descriptions: `TypeDescription`, `FieldDescription`, `FieldKind` (`Json`, `Enum`, `Proto` plus the plain kinds), the `secret` and `content` flags (5.1), `cli_position` (`x-rastai-cli-position` in `types.json`); `field`, `list_of`, `enum_of`, `type_description` (a type under a given schema id), `REQUIRED`, `OPTIONAL`, `describe_kind`; `describe_all_types`, `find_description` (`describe/registry.rs`); the layer-2 walk `find_mismatches`, `StructureCheck`, `StructureMismatch`, `MismatchKind` (`describe/structure_check.rs`). Commands (`commands/`, one file per core area): `parse_arguments` (a command's `arguments_json` as its `<Name>Args`: the strict reader, then layer 2 against its description with every problem's JSON pointer; a command without a description, a plugin's, must be a JSON object), `result_json` (a handler's result as the text `ExecuteResponse.result_json` carries), `describe_arguments`, `describe_result`, `describe_command_types` (every command type, which `describe_all_types` lists), `command_schema_id` (`rastai.command.<command_id>/1`, the schema id all of one command's types share), `COMMAND_TYPES` and `CommandTypes` (each core command id with its two describe functions), one `<Name>Args` and `<Name>Result` per core command with `describe_<name>_args` and `describe_<name>_result` (6.5), and the parts they share: `JobSummary`, `NodeSummary`, `PluginSummary`, `SettingKeySource`, `TokenSummary`, `TrainingPlan`, each with its `describe_` function; `TrainJobArgs` and `describe_train_job_args` (a `train` job's `arguments_json`, 4.4); `json_schema_for`, `read_plugin_types` (M4), `HandlerEventArgs` (M5). Byte formats: `plan_safetensors`, `TensorPlan`, `SafetensorsLayout` (`safetensors/writer.rs`, the layout planner: sorted names, metadata first, the header padded to 8 bytes; M2-13), `read_safetensors_header`, `read_tensor_bytes` (`safetensors/reader.rs`, the reader over a `ByteSource`: the length and header are read, then the one check, then tensor bytes on demand; M2-13), `check_safetensors_header` (the one strict header check, 2.4 rule 10: the header JSON and the data section's length in, an accepted `SafetensorsHeader` or the first problem's `RRS-E60xx` diagnostic out), `read_safetensors_header_length` (the header length from a file's first 8 bytes and its length, refused before any header byte is read), `SafetensorsHeader`, `TensorEntry`, `HEADER_LENGTH_BYTES`, `MAX_HEADER_BYTES` (100 MiB), `METADATA_KEY` (`safetensors/header_check.rs`), `SafetensorsDtype`, `SAFETENSORS_DTYPES` (the 15 dtype names with their element sizes), `dtype_from_name`, `dtype_name`, `dtype_element_bytes` (`safetensors/dtypes.rs`), `plan_gguf` (M5), `encode_gguf_tensor` (M5), `read_gguf_header` (M3), `GgufHeader` (M3), `GgufTensorInfo` (M3), `gguf_tensor_bytes` (M3), `write_zip_stored` (M2), `write_small_zip` (M2), `ZipSource` (M2), `ZipUnwritable` (M2; the `FormatsError` variant of `RRS-E1008`, `zip/writer.rs`), `ZIP_DOS_TIME` (M2; the fixed 1980-01-01 00:00 of every entry, 6.7), `list_zip_entries`, `ZipEntry`, `ZipMethod`, `copy_zip_entry`, `read_zip_entry` and the zip errors `ZipEntryEscapes`, `ZipLimit`, `ZipMalformed` and `ZipUnsupported` (`zip/reader.rs`, M2-22), `zip/inflate.rs` with `InflateStream`, `new_inflate_stream`, `inflate_chunk` and `InflateProgress` (M2-22), `crc32.rs` (`crc32`, `update_crc32`: the one CRC-32/IEEE table, equal to Python's `zlib.crc32`, for event-log frames and zip entries, 7.1). Hashing: `hash_bytes`, `StreamHasher` (`new_stream_hasher`, `update_stream_hasher`, `finish_stream_hasher`), `content_hash_of_value`, `model_hash`. Undo: `apply_patch`, `diff_values`, `JsonPatchOperation`, `PatchOp`. Wheel: module `rastai_formats._native` (crate `rastai-formats-python`), whose functions take and return `bytes` and `str`: `read_document`, `load_model_spec`, `write_document`, `content_hash`, `hash_bytes`, `read_safetensors_header_length` (an integer back) and `check_safetensors_header` (the accepted header as JSON text: `tensors` with `name`, `dtype`, `shape`, `start`, `end` in data-section order, `metadata`, `data_start`); exception `FormatsValidationError` (its one argument is the diagnostics, a JSON array of the 4.1 fields). |
| `rastai-core` | `CommandRow`, `descriptor_from_row`, `COMMANDS`, `CommandRegistry`, `CommandFilter`, `CommandOutput`, `load_core_commands`, `add_plugin_commands`, `remove_plugin_commands`, `find_command`, `list_commands`, `check_scope`, `RETIRED_COMMANDS`, `RetiredCommand`; naming: `cli_words`, `command_id_from_cli_words`, `flag_name`, `mcp_tool_name`, `command_id_from_mcp_tool_name`, `javascript_wrapper_name` (the typed JavaScript wrapper's name, which `rastai-codegen` calls), `check_command_id`, `negated_flag_name` (a boolean argument's off flag: `fail_fast` → `--no-fail-fast`, layout 9.4), `GLOBAL_FLAGS` (the global flags of the `rastai-cli` row below, which no command argument may take as its flag or off flag; `tests/command_table.rs` and the plugin host refuse one), `ALIASES` (`doctor` → `system.doctor`, `rerun` → `run.rerun`) and `CLI_MODE_WORDS` (`open`, `serve`, `node serve`, `node init`, `node check-update` (L2), `tunnel`, `mcp`, `validate`, `version`, `storage rebuild-index`, `help`): the CLI's fixed words, moved here in v1.2 so codegen can read them; `rastai-cli`'s `modes.rs` uses them; event types (`event_types.rs`): `EVENT_TYPES`, `EventTypeRow` (the core event-type table, moved here from `rastai-server` in v1.2, 7.3); errors: `CoreError` (the crate's one error enum, 12.2); principals and scopes: `Principal`, `PrincipalKind`, `owner_principal`, `principal_label`, `Scope` (with `Scope::Plugin(String)`), `FIXED_SCOPES`, `scope_name`, `parse_scope`, `token_preset_scopes`, `scopes_allow`; wire (`wire.rs`): `diagnostic_to_proto`, `diagnostic_from_proto`; states (`states.rs`, 9): for each of job, run, model, lease, node, sandbox, plugin and eval run, a name, a parse, a transition check and a terminal check: `job_state_name`, `parse_job_state`, `job_transition_allowed`, `is_terminal_job_state`, `run_state_name`, `parse_run_state`, `run_transition_allowed`, `is_terminal_run_state`, `model_state_name`, `parse_model_state`, `model_transition_allowed`, `is_terminal_model_state`, `lease_state_name`, `parse_lease_state`, `lease_transition_allowed`, `is_terminal_lease_state`, `node_state_name`, `parse_node_state`, `node_transition_allowed`, `is_terminal_node_state`, `sandbox_state_name`, `parse_sandbox_state`, `sandbox_transition_allowed`, `is_terminal_sandbox_state`, `plugin_state_name`, `parse_plugin_state`, `plugin_transition_allowed`, `is_terminal_plugin_state`, `eval_run_state_name`, `parse_eval_run_state`, `eval_run_transition_allowed`, `is_terminal_eval_run_state`, `job_kind_name` (a job kind as `jobs.kind` holds it, 9.1: `train`; moved here from `rastai-server` so the daemon and the rebuild name kinds alike) and `run_kind_name` (a run kind as `runs.kind` holds it and `run.json` writes it, 9.5: `train`; one owner for the daemon's new rows and the rebuild's); proto JSON: `job_spec_to_json` (M1), `job_spec_from_json` (`job.json`'s `job_spec` read back on reattach, and `run.json`'s when the daemon launches a queued job), `hardware_profile_to_json` (`job.json`'s `hardware_profile`, M1), `node_telemetry_to_json` (`node.status`'s `telemetry`, M1-47), `hardware_profile_from_json` and `hardware_fingerprint_to_json` (the node's `hardware_profile.json`, 4.4, M2-20) and the same pair for `SamplingSettings` (M1); settings (`settings.rs`, `settings_defaults.rs`): `SettingsSource`, `SettingsLayer`, `ResolvedSettings`, `default_settings`, `settings_from_environment`, `settings_from_flags`, `resolve_settings`, `setting_bool`, `setting_u64`, `setting_text`, `NodeSettings`, `node_settings`, `GatewaySettings` (M1), `gateway_settings` (M1); paths (`paths.rs`, one function per row of 8.1): `PathEnvironment`, `DataPaths`, `read_path_environment`, `resolve_paths`, `hf_cache_dir`, `user_settings_path`, `keybindings_path`, `layouts_dir`, `chat_template_override_path`, `desktop_window_path`, `owner_token_path`, `encrypted_secrets_path`, `rastai_db_path`, `vault_db_path`, `rastai_db_pre_update_path`, `vault_db_pre_update_path`, `rastai_db_broken_path`, `rastai_db_rebuilding_path`, `rastai_db_salvage_path`, `blobs_dir`, `runs_dir` (`<data>/runs/`, which the rebuild lists), `run_dir`, `run_events_log_path`, `daemon_events_log_path`, `daemon_events_segment_path`, `daemon_key_path`, `node_key_path`, `paired_daemons_path`, `known_nodes_path`, `ssh_known_hosts_path`, `hardware_profile_path`, `environments_dir` (`<data>/envs/`: the node's uv environments from M2-16; the daemon also lists its folders as its embedded node's named environments, which is how a developer links `.dev/envs/cpu` there), `environment_dir`, `environment_sync_record_path` (8.1's sync record of a running uv sync, M2-16), `python_dir`, `bin_dir`, `plugin_dir`, `plugin_data_dir`, `llama_server_build_dir`, `projects_dir`, `torch_cache_dir`, `uv_cache_dir`, `tokenizer_cache_dir`, `plugin_tokenizer_cache_dir`, `hf_header_cache_path`, `uploads_dir`, `updates_dir`, `command_help_cache_path`, `hf_lock_path`, `daemon_log_path`, `node_log_path`, `llama_server_log_path`, `daemon_session_path`, `crash_reports_dir`, `daemon_socket_path`, `daemon_lock_path`, `daemon_port_path`, `node_socket_path`, `node_hub_socket_path`, `worker_host_socket_path`, `job_socket_path`, `remote_node_socket_path`, `remote_node_hub_socket_path`, `desktop_lock_path`, `desktop_socket_path` (rows without a function get one with the code that first needs them: `vault.db.damaged-<unix_ms>`, `backups/` and the node self-update files (L2); the crash and panic report files in `crash-reports/` (M6-E05); and two paths outside the five roots, the preinstalled plugins under the install prefix (M4-E02) and the node's systemd unit (M9-E02)); ids and randomness: `IdPrefix`, `id_prefix_text`, `new_id(prefix)` (8.6), `id_has_prefix`, `node_id_from_public_key`, `random_bytes(count)` (from `/dev/urandom`), `encode_base32`, `decode_base32`, `base32_length` (`crockford.rs`); time (`time.rs`): `now_unix_ms`, `format_rfc3339`, `parse_rfc3339`; versions: `APP_VERSION`, `PLUGIN_API_VERSION`, `NODE_PROTOCOL_VERSION`, `WORKER_PROTOCOL_VERSION`, `API_PACKAGES` |
| `rastai-store` | `Store`, `open_store`, `close_store`, `IndexWrite`, `VaultWrite` (M3), `write_index`, `write_vault` (M3), `queue_vault_write` (M3), `VaultCommit` (M3), `wait_for_commit` (M3), `IndexWriter`, `writer_batch_count` (batches the writer thread has applied, each one transaction; the convoy test reads it), `ReaderPool`, `open_index_reader`, `open_index_readers` (read-only connections to a running daemon's `rastai.db` from another process, never creating or writing it: the kill -9 tests, M1-48), `open_vault_reader` (M3), `IndexReader`, `IndexReaderGuard`, `VaultReaderGuard` (M3); migrations and SQLite, crate-private so no other crate runs SQL or opens a second write connection: `INDEX_MIGRATIONS` and `INDEX_DATABASE_SETTINGS` (`store.rs`), `Migration`, `DatabaseSettings` and `open_database_for_writing` (`sqlite.rs`, the one rusqlite file); public only as opaque handles in the crate's signatures: `SqliteConnection`, `SqliteTransaction`; public reads: `read_index_schema_version`, `list_table_columns`, `TableColumns`, `list_every_table_rows` and `TableRows` (`table_name`, `column_names`, `rows`: every table with every row as text, so two indexes compare table by table); index rows and reads (`index/`, one read function per query, each taking a row struct, id or filter): `RunRow` (with `archive_state`, read back only), `JobRow`, `RunFilter`, `get_run`, `list_runs`, `get_job`, `JobFilter`, `list_jobs` (jobs by run, state and node, newest first, at most `limit`; ids carry their time), `JournalStartedRow`, `JournalRow`, `find_journal_by_idempotency_key`, `get_journal`, `DocumentRow`, `UndoStepRow`, `get_document`, `list_undo_steps`, `ProjectRow`, `TokenRow`, `NodeRow`, `PluginRow`, `list_nodes` (the embedded node first), `get_project`, `find_token_by_hash`, `list_tokens` (every token, revoked ones included, oldest first: `token.list` and the gate's token cache), `JournalFinishedRow` and `IndexWrite::JournalFinished` (a command's outcome and its redacted `result_json`, written by `execute_command`; a row already finished keeps its first finish), `IndexWrite::RevokePluginTokens` (every live token whose `created_by` chain leads to a plugin; `IndexWrite::RevokeToken` sweeps a token's chain the same way, 8.2), `StoreError::TokenCreatorRevoked` (an `IndexWrite::InsertToken` whose `token:` creator is revoked or gone; its code is `RRS-C1006`, 8.2), `get_node`, `get_plugin`, `get_log_cursor`, and the crate-private `set_log_cursor` (it takes the writer's `SqliteTransaction`; the indexer calls it, M1-25); errors: `StoreError` (the crate's one error enum, 12.2); `HandlerCall` (M5), `list_pending_handler_calls` (M5), `vault_writes_for_records` (M3); event logs (`event_log/`, 7.1): `EVENT_LOG_HEADER`, `FRAME_HEADER_BYTES`, `EVENT_RECORD_FORMAT_VERSION` (1; a reader refuses any other), `FrameHeader`, `encode_frame`, `decode_frame_header`, `body_matches_header`, `decode_frame_body` (`frame.rs`, the one file that encodes or decodes frame bytes); `EventLogReader`, `FrameRead`, `open_event_log`, `open_event_log_at` (reads on from a frame an earlier read reached; the node's tail resumes with it), `read_next_frame`, `reader_offset` (where the whole frames read so far end) (`reader.rs`); `EventLogWriter`, `SyncPolicy`, `create_event_log`, `open_event_log_for_append`, `append_event`, `sync_event_log`, `truncated_tail_bytes` (the torn-tail bytes the open cut off, which the caller logs as `RRS-S2001`) (`writer.rs`); `append_raw_frame` (one whole frame made by another writer, as it is, with the log's next sequence: the daemon's mirror of a remote run, archive restores), `apply_event_record` (the one indexing path, also for restored frames; `indexer.rs`), `IndexWrite::ApplyRunEvents` and `IndexWrite::ApplyDaemonEvents` (a batch's rows and its log's ack in one transaction, skipping records at or below the ack; the daemon variant names its segment's `log_name`), `rebuild_index`, `RebuildOptions` (`verify_blobs`; `pause_at`, the tests' `RASTAI_TEST_PAUSE_AT` point, 15.9), `RebuildReport` (`runs`, `records`, `artifacts`, `old_index_path`, `diagnostics`; `documents`, `models` and `pruned_run_stubs` arrive with the scans and stubs of M2, M4 and M11), `COLUMNS_NOT_REBUILT` and `ColumnsNotRebuilt` (the columns no durable source holds: `command_journal`'s started and result columns, `runs.project_id`, `schema_migrations.applied_unix_ms`), `TABLES_NOT_REBUILT`, `rebuilt_table_differences` (how a rebuilt index differs from the live one beyond those columns and tables; both crates' `tests/rebuild_index.rs` check with it), `PAUSE_AFTER_RUN_FOLDERS`, `PAUSE_BEFORE_SWAP`, `PAUSE_BEFORE_RENAME` (`rebuild.rs`); the daemon log's segments (`event_log/daemon_log.rs`, moved here from `rastai-server` so the daemon and the rebuild name them alike): `DaemonLogSegment` (`segment_number`, `log_name`, `path`), `daemon_log_segments`, `daemon_log_name`; `store_error_diagnostic` (`error.rs`: the one place a `StoreError` becomes its catalog `Diagnostic`, moved here from `rastai-server` so the rebuild's report uses it too); `list_table_rows` (every row of one table as text, sorted, for whole-table comparisons; `index/reads.rs`); blob store (`blobs/`, 8.4): `BlobStore`, `PutMode` (`Copy`, `HardLink`), `put_bytes`, `put_file`, `open_blob`, `has_blob`, `verify_blob`; `take_daemon_lock`, `DaemonLock`, `free_bytes`, `check_free_space` (`disk_space.rs`, ADR-0033), `write_config_file` (`config_files.rs`: a temporary file beside the target, fsynced, renamed over it, the folder fsynced; `StoreError::ConfigFileWriteFailed`, `RRS-S3005`, or `RRS-S3002` for a full disk); `delete_gateway_log_older_than(cutoff_unix_ms)` (M3) (retention, local only, writes no outbox row, 8.3); archive path (M3-E02 for the outbox switch, M11 for the rest): `set_vault_change_recording`, `RawFrame`, `RawFrameRead`, `read_next_raw_frame`, `frame_bytes_from_body`, `list_archive_cursors`, `list_journal_rows_after`, `list_vault_changes_after`, `list_prune_candidates`, `IndexWrite::SetArchiveCursor`, `IndexWrite::MarkRunsArchived`, `IndexWrite::ResetArchiveCursors`, `VaultWrite::DeleteConversation`, `VaultWrite::RestoreConversation`, `VaultWrite::TrimVaultChanges`; `WRITER_BATCH_MAX` (256, equal to `INDEX_BATCH_RECORDS`); (L2) `backups.rs` snapshots and salvage |
| `rastai-transport` | `TransportError` (the crate's one error enum, 12.2); local sockets (`local_socket.rs`, `peer.rs`): `LocalListener`, `LocalStream`, `SOCKET_DIRECTORY_MODE`, `bind_local_socket`, `accept_local`, `connect_local_socket`, `PeerIdentity`, `check_same_user`; gRPC over them (`grpc_channel.rs`): `connect_grpc_channel`, `serve_grpc_on_socket`; nodes: `NodeTarget`, `NodeConnection`, `open_node_connection`, `node_channel`, `close_node_connection`; `SshSession` (M9), `SshOptions` (M9), `SshForwards` (M9), `RemoteOutput` (M9), `run_remote_command` (M9), `upload_over_ssh` (M9), `start_ssh_forwarding` (M9); HTTP (`http_client.rs`): `HttpTarget` (`Https`, `LoopbackHttp`, and `LocalSocket` for HTTP over daemon.sock), `HttpRequest`, `HttpResponse`, `HttpStream`, `send_request`, `open_response_stream`, `next_body_chunk`, `EgressTag` and `EgressReport` (M2-14; every outbound HTTPS request carries an egress tag, else `RRS-N3008`), `EGRESS_REPORT_INTERVAL_SECONDS` (M2-14), `SseEvent` (M3), `SseReader` (M3), `PartialFile` (M9), `TRANSFER_CHUNK_BYTES` (M9); `sha256_digest` (M2), `Sha256` (M2-17: the incremental form that `sha256_digest` wraps; `new`, `update`, `finish_hex`), `hmac_sha256` (M2) (in `http_client.rs`, from the rustls crypto provider: HF file checks, llama-server builds, SigV4 later; 2.5) |
| `rastai-sandbox` (M5) | `DockerEngine`, `SandboxManager`, `SandboxTable`, `SandboxRecord`, `SandboxReservation`, `reserve_sandboxes`, `release_reservation`, `remove_job_sandboxes`, `adopt_existing_containers`, `stop_egress_network`; files `manager.rs`, `container_spec.rs`, `deadlines.rs`, `orphan_sweep.rs`, `egress_proxy.rs` (the HTTP CONNECT proxy on network `rastai-egress-<run_id>`, M7-E02), `engine_http.rs` |
| `rastai-gateway` (M3) | `Gateway`, `GatewayPlace`, `ChatRequest`, `CompletionRequest`, `PromptTokens`, `PreparedPrompt` (`route`), `RouteTarget`, `route_model`, `prepare_chat` (route, render, encode, BOS rule, context check, seed; no I/O), `run_chat` (generate, stream, log), `generate_chat` (both, for `/v1`), `set_served_presets`, `set_served_models`, `set_tokenization_overrides`, `gateway_routes` (the axum router `rastai-server` mounts), `GenerateSummary`, `StopKind` (`StopToken`, `StopString`), `retention_cutoff_unix_ms` (`privacy.rs`), `StreamItem`, `StreamedToken`, `TokenSink`, `FinishReason`, `TokenizedChat`, `ServedModel`, `ServedPreset`, `TokenizerFiles`, `TokenizerCache`, `check_tokenizer_parity`, `target_mask.rs`, `NamedAdapter`, `AdapterRequest`, `AdapterResult`, `Adapter`, `DaemonForwardAdapter`, `SecretReader`, `LogSink`, `LogCommit`, `ToolCallFormat` |
| `rastai-mcp` | `McpError` (the crate's one error enum, 12.2), `error_diagnostic`; JSON-RPC (`jsonrpc.rs`): `JsonRpcId`, `JsonRpcMessage`, `parse_message`, `message_json`, `error_reply`, `diagnostic_reply` (an error reply that carries a diagnostic as its `data`), `MAX_MESSAGE_BYTES` (4 MiB), the JSON-RPC error codes `PARSE_ERROR`, `INVALID_REQUEST`, `METHOD_NOT_FOUND`, `INVALID_PARAMS` and `RASTAI_ERROR` (-32000: a Rastai diagnostic); revisions (`protocol_versions.rs`): `SUPPORTED_PROTOCOL_VERSIONS`, `pick_protocol_version`; the server (`server/`): `McpSession`, `new_session`, `McpStep`, `handle_message`, `McpTool`, `ToolOutcome`, `tool_from_command`, `tools_for_principal` (the tools a principal may call: registry commands its scopes allow, `check_scope`), `tools_list_result`, `tool_call_reply`; the bridge (`bridge.rs`): `DaemonEndpoint`, `run_stdio_bridge`, `run_bridge` (the bridge over any line stream; `run_stdio_bridge` gives it stdin and stdout); the client: `McpConnection` (M7), `LineChannel` (M7) |
| `rastai-node` | `NodeError` (the crate's one error enum, 12.2), `node_error_diagnostic`; entry (`node.rs`): `NodeOptions` (with `hardware_sources` and `jobs`), `NodeMode`, `NodeState`, `run_node`; identity (`identity.rs`, the one Ed25519 wrapper): `NodeIdentity` (`public_id` is the base32 of the public key), `load_or_create_identity`, `sign_challenge`, `verify_challenge`, `public_key_bytes`, `daemon_id_from_public_key`, `public_key_from_id` (the daemon uses them for `daemon.key`); handshake (`handshake.rs`): `answer_handshake`, `daemon_challenge_bytes`, `node_challenge_bytes`, `read_paired_daemons`, `pin_daemon_key`, `HandshakeTable`, `DaemonSession`; hardware (`hardware.rs`): `HardwareSources`, `system_hardware_sources`, `detect_hardware`, `DetectedHardware`, `GpuAddress`; jobs (`jobs/supervisor.rs`, `jobs/spawn.rs`, `jobs/signals.rs`, `jobs/exit_cause.rs`, `jobs/job_file.rs`, `jobs/log_lines.rs`): `start_job`, `signal_job`, `list_jobs`, `register_worker`, `set_job_state`, `JobOptions` (the register timeout, the stop grace, the reconnect timeout of a reattached job and the environments a node runs jobs in; tests shorten the times), `JobEnvironment`, `default_job_options`, `JobFile`, `recorded_process` (the worker `job.json` names, only when it leads its own process group), `ProcessIdentity`, `is_running_process` (the recorded process, not exited), `leads_own_group` (a recorded pid above 1 that leads its own group: the rule before any group signal of a recorded process, M2-16), `own_process_group` (the node's own group, never signalled, M2-16), `classify_exit`, `ExitFacts`, `classify_vanished` and `VanishedFacts` (the end of a reattached job whose process is gone, with no exit code), `JobOutcome`, `NodeKill`; reattach (`jobs/reattach.rs`): `reattach_jobs`, `HOST_RECONNECT_TIMEOUT_SECONDS`; the `doctor_selftest` job's launches (`jobs/self_test.rs`, M2-20, 4.4): `launch_self_test_job`, `SelfTestJob`, `SelfTestTimes` (the watchdog's two clocks; tests shorten them), `default_self_test_times`, `SELF_TEST_START_TIMEOUT_SECONDS`, `SELF_TEST_GPU_TIMEOUT_SECONDS`, `SelfTestLog`, `read_self_test_log`, `gpu_in_progress`, `listed_progress`, `load_self_test_verdicts`, `current_pick`, `self_test_spec_refusal`, `SelfTestSignal`, `self_test_signal`, `forget_self_test_cancel`, `apply_vanished_self_test`, `reattach_self_test`, `reattached_self_test_job`, `relaunch_message`, `LaunchFacts`, `facts_of_exit`, `node_verdict`, `launch_end`, `watchdog_kill_cause`, `made_in_current_pick`, `clean_worker_verdict`, `clean_text`, `NodeKill::SelfTestWatchdog`, `NodeState.profile_file_lock`; the hardware profile file (`hardware_profile.rs`, M2-20, 4.4): `ProfileFile`, `ReadProfile`, `SelfTestSection`, `CurrentPick`, `read_hardware_profile_file`, `write_hardware_profile_file`, `starting_profile`, `verdicts_are_current`, `pick_verdicts`, `merge_verdicts`, `self_test_gpu_indices`, `gpu_refusal_reason`, `log_unusable_gpus`, `HARDWARE_PROFILE_MAX_BYTES`; environments (M2-20): `UnsupportedGpu` (`EnvironmentChoice.unsupported_gpus`), `environment_vendor`, `ready_environment`; heartbeats (`heartbeat.rs`, `hub_client.rs`): `start_heartbeat_loop`, `HeartbeatLoop`, `request_heartbeat`, `build_heartbeat`, `send_heartbeat`; `WorkerHostServer`, `serve_worker_host`, `JOB_TOKEN_METADATA_KEY` (`worker_host_service.rs`); `SESSION_TOKEN_METADATA_KEY` (`rastai-session-token`, 4.4), `session_token_from_metadata`, `request_with_session_token` (`handshake.rs`, M1-47); `JobTable` (M1), `JobRecord` (M1), `WorkerLink` (M1); run events (`run_events.rs`): `RunEventPositions`, `watch_run_events`, `NODE_REPORT_SEQUENCE` (0, the sequence of the node's report that ends a damaged stream, 4.4); live (`live.rs`): `LiveHub`, `publish_live_event`, `close_live_subject`, `take_live_event`, `dropped_live_events`, `watch_live`; `LeaseTable` (M3), `LeaseDecision` (M3), `decide_lease` (M3), `ModelTable` (M3), `FastEngine` (M3), `LlamaServerLaunch` (M3), `LlamaServerProcess` (M3), `FastQueue` (M3), `EngineBuild` (M3), `EnvironmentChoice`, `JobPermissions` (M1), `HubConnection`, `JobEventLogSink` (M5); the kill -9 tests' hook (`pause_points.rs`, M1-48, debug builds only): `pause_at`, `is_pause_point`, `worker_test_pause_variable` (hands `RASTAI_TEST_PAUSE_AT` to a worker), `TEST_PAUSE_VARIABLE`; files `identity.rs`, `handshake.rs`, `hardware.rs`, `hardware_profile.rs` (M2-20), `jobs/self_test.rs` (M2-20), `telemetry.rs`, `node_service.rs`, `run_events.rs`, `live.rs`, `jobs/reattach.rs`, `heartbeat.rs`, `hub_client.rs`, `fast_runtime.rs` (M3), `downloads.rs` (M2), `transfers.rs` (M9), `gym_tools.rs` (M7), `hf_upload.rs` (M5), `plugin_modules.rs` (M4), `spawn.rs` (M1), `signals.rs` (M1), `environments.rs`, `self_update.rs` (M9) |
| `rastai-archive` (M11) | `ArchiveError`, `ArchiveTarget` (`Folder`, later `S3`), `build_upsert` (all write SQL, in `upsert.rs`), `sync_archive`, `prune_archived_runs`, `restore_from_archive`, `verify_archive`, `purge_archive`, `run_archive_migrations`, `ArchiveSettings`, `archive_settings`, `ArchiveCredentials`, `SyncScope`, `ProjectRule`, `ArchiveState`, `ArchiveStatus`, `SyncReport`, `PrunePlan`, `plan_prune`, `RestoreRequest`, `PurgeSelection`, `AdminCredentials`; files `mysql.rs` (the only `mysql_async` import), `objects/folder.rs`, `objects/s3.rs` and `sigv4.rs` (later) |
| `rastai-server` | `Server` (with `shutdown`, the flag `request_shutdown` sets), `build_server`, `run_daemon`, `DaemonOptions`, `ServerError` (the crate's one error enum, 12.2), `server_error_diagnostic` (a startup error as its catalog diagnostic, every placeholder filled; `rastai serve` prints it); startup and shutdown (`daemon.rs`, `shutdown.rs`): `start_daemon` (every step of `run_daemon` up to serving, so tests start a daemon on temporary folders), `RunningDaemon` (with `embedded_node`), `start_embedded_node`, `EmbeddedNode`, `stop_embedded_node`, `connect_to_node`, `ServerParts` (what `build_server` puts together), `request_shutdown`, `stop_on_signals`, `wait_for_shutdown`; `auth_files.rs`: `ensure_owner_token`, `lowercase_hex` (the text form of every secret the daemon hands out); `Server` fields `registry` (the core table with each command's argument and result types and schemas filled in, layout 10.2), `settings_overrides` (the environment and `--set` layers `settings.set` resolves with again), `idempotency_locks` (one `IdempotencyKeyLock` per principal and key while a command with that key runs), `http_port` (set once the listener is bound; `token.login_code.create` reports it), and `mcp_sessions` (the open MCP sessions of `/mcp`, in memory only); the command layer (`commands/`): `CommandContext` (`context.server.gateway`), `execute_command`, `check_arguments`, `dispatch`, `not_available_code` (a command area's "not available yet" code, catalog/README.md), `IdempotencyKeyLock`, `arguments_hash` (`commands/journal.rs`: the keyed hash the idempotency check compares, 8.2); `Server` fields `bus`, `daemon_log` and `tailed_run_ids` (the runs with a live tail, so a reconnect never starts a second one); `Server` field `plugin_host_lock` (the plugin-host lock of 8.2's "Token creators and revocation": a `plugin:` creator's `token.create` against `disable_plugin`); `Server` field `token_create_pause` and `TokenCreatePause` (a test seam, `None` in a running daemon: a test stops the next `token.create` between its checks and its insert, so it can put a disable inside the plugin-host lock's window); `Server` field `start_job_pause` and `StartJobPause` (the same kind of seam, just before the `StartJob` RPC in `start_job_on_node`, nodes/node_links.rs: a test holds the call there, so a heartbeat applied meanwhile shows that whatever lock the launch holds around the call is not the job lock); the bus (`events/bus.rs`): `Bus`, `BusFilter`, `new_bus`, `publish`, `events_after` (`RRS-C0401` for a gap outside the buffer or a sequence from before a restart; 0 is a new stream), `subscribe`, `event_matches`, `bus_event_from_record`, `BUS_BUFFER_EVENTS` (the default of `daemon.bus_buffer_events`); the daemon's own log (`events/daemon_events.rs`): `record_daemon_event`, `DaemonLog`, `new_daemon_log`, `DAEMON_LOG_SEGMENT_BYTES` (256 MiB), `DAEMON_SOURCE` (`daemon`) (the segments' names come from `rastai-store`'s `daemon_log.rs`); run-log indexing (`indexing/`): `RunEventSource` (the node a run's records come from: `node_id`, `is_remote`, `watch_run_events`; `NodeConnection` implements it), `start_run_tails` (each new tail's run id and task; the one function that tails a node's open runs after a connect), `spawn_run_tail` (one run's tail, claimed before it returns), `open_run_ids`, `replay_daemon_log`; `wait_until_stopping` (`shutdown.rs`: what streams and run tails select on); `Server` fields `identity` (`daemon.key`), `nodes` and `scheduler` (`Scheduler`'s `job_state_lock` and `launch_lock`); the node links (`nodes/node_links.rs`): `NodeLink`, `NodeTransport`, `NodeLinks`, `NodeConnection` (a node's channel and session token for the daemon's life), `embedded_node_links`, `embedded_node_id`, `node_is_known`, `link_is_connected`, `link_state`, `link_telemetry`, `session_token_is_current`, `node_of_session_token`, `note_heartbeat`, `run_event_source`, `write_node_rows`, `connect_node`, `start_job_on_node`, `signal_job_on_node`, `list_jobs_on_node`, `get_hardware_on_node` (M2-20: the node's live `HardwareProfile`, for `system.doctor`, the automatic self-test and the support bundle's `GetHardware`), `watch_node_links`; the self-test (`scheduler/self_tests.rs`, M2-20, 4.4 and 6.7): `submit_self_test` (the node's live `doctor_selftest` job, or a new one, under `Scheduler.launch_lock`), `SelfTestJob`, `start_automatic_self_test`, `AutomaticSelfTests` (the automatic run's bound, in memory), `has_untested_gpu`, `DOCTOR_SELFTEST_KIND`; `system.doctor`'s handler file `commands/handlers/doctor.rs` (M2-20); `NodeHubService` (`nodes/node_hub.rs`): `serve_node_hub`, `apply_heartbeat`; reconciliation (`nodes/reconcile.rs`): `SnapshotScope`, `reconcile_node`, `apply_job_snapshot`, `record_job_changes`, `job_change`, `mark_running_jobs_lost`, `fail_unlaunchable_job`, `cancel_queued_job`, `tail_then_settle`, `settle_run`, `settle_runs_later`, `daemon_written_run_end` (the run end the daemon writes for a job that ended without one, 9.5), `read_job`; the scheduler (`scheduler/`): `Scheduler`, `new_scheduler`, `wake_scheduler`, `submit_job`, `run_scheduler` (`queue.rs`), `RunStart`, `write_run_record`, `read_run_job_spec`, `launch_job` (`launch.rs`), `pick_node`, `node_is_ready` (`placement.rs`); handlers `commands/handlers/job.rs` (`job_summary`, `read_jobs`), `commands/handlers/node.rs` (`node_summaries`), `commands/handlers/train.rs`; request gate (`http/gate.rs`): `check_request_gate`, `read_request_head` (the header reading the `request_gate` fuzz target covers), `RequestHead`, `Listener`, `LOGIN_PATH`, `HEALTH_PATH`, `MISSING_HEADER_TEXT` (how a refusal names a header that wasn't sent; the login endpoint uses it too); sessions (`http/sessions.rs`: login codes, origin-bound sessions, idle expiry, the scoped tokens' hashes): `AuthState`, `LoginCode`, `Session`, `NewLoginCode`, `NewSession`, `new_auth_state`, `session_cookie_name`, `create_login_code`, `redeem_login_code`, `find_live_session`, `touch_session`, `session_cookie_header`, `ScopedToken`, `add_scoped_token`, `revoke_scoped_token`, `remove_scoped_token` (takes back the entry of a `token.create` whose insert failed, 8.2), `revoke_all_scoped_tokens` (how the cache fails closed when a committed revoke can't be read back, 8.2), `find_scoped_token`; HTTP (`http/`): `build_router`, `refusal_response` (`router.rs`), `listen_http`, `HttpListeners`, `SocketPeer`, `candidate_ports`, `bind_tcp`, `remove_runtime_files`, `FIRST_DEFAULT_PORT`, `LAST_DEFAULT_PORT`, `LOOPBACK_ADDRESS` (`listeners.rs`), `health_body`, `health_endpoint` (`health.rs`), `WebAsset`, `WEB_ASSETS`, `CONTENT_SECURITY_POLICY` (`web_assets.rs`: the embedded app's files and the policy every response carries), `handle_mcp_post`, `McpHttpReply` (`mcp_endpoint.rs`: `POST /mcp`, MCP over Streamable HTTP, run as the bearer token's principal on both listeners); Connect JSON (`http/connect_json.rs`): `execute_request_to_json`, `execute_request_from_json`, `execute_response_to_json`, `execute_response_from_json`, `diagnostic_to_json`, `diagnostic_from_json`, `list_commands_request_to_json`, `list_commands_request_from_json`, `list_commands_response_to_json`, `list_commands_response_from_json`, `command_descriptor_to_json`, `command_descriptor_from_json`; Connect envelopes (`http/connect.rs`): `stream_message_envelope`, `end_of_stream_envelope`, `connect_error_json` (the Connect error envelope, its one detail the `Diagnostic`); `EventService.Subscribe` (`http/event_endpoint.rs`); chains: `record_chain_event` (M5), `resume_chains` (M5), `ChainStep` (M5), `ChainAction` (M5), `next_chain_action` (M5), `start_next_chain_step` (M5); policy: `check_data_policy` (M3), `PolicyTarget` (M3) (with `PolicyTarget::ArchiveDatabase`, M11), `policy_target_for_route` (M3) (`policy.rs`); plugin host (`plugin_host/`: `capabilities.rs`, `discovery.rs`, `load.rs`, `contributions.rs`, `lifecycle.rs`): `HostCapability`, `FirstPartyCapability`, `CapabilityStatus`, `HOST_CAPABILITIES`, `FIRST_PARTY_CAPABILITIES`, `AvailableCapability`, `available_capabilities`, `negotiate_capabilities`, `NegotiationResult`, `state_after_negotiation`, `negotiation_diagnostics`, `LoadedPlugin`, `PluginSource`, `PluginHost` (the `Server` field `plugins`: every plugin discovery found, and `state_changes`, the `plugin.state_changed` records made under its lock, which go to `record_daemon_event` as soon as the lock is released), `discover_plugins`, `load_all_plugins`, `load_plugin`, `unload_plugin`, `disable_plugin` (what `plugin.disable` (M8) calls; it revokes the tokens the plugin made, 8.2), `revoke_tokens_of_gone_plugins` (the start sweep of 8.2, `lifecycle.rs`), `check_module_isolation` (the 8.8 rule the module start (M4) follows: `RRS-P2005` or `RRS-P2001`), `commands/handlers/plugin.rs`, `match_event_handlers` (M5), `deliver_handler_calls` (M5), `deliver_pending_handler_calls` (M5); `VaultLogSink` (M3); ModelSpec analysis: `DesignStats` (M6), `compute_design_stats` (M6), `estimate_memory_bytes` (M6), `check_fits` (M6), `estimate_time_seconds` (M6), `TrainingMemoryEstimate` (M5), `estimate_training_memory` (M5), `largest_micro_batch` (M5), `plan_layer_placement` (M6), `PlacementUnit` (M6), `GpuBudget` (M6), `LayerPlacement` (M6); files `commands/handlers/chat.rs` (M3), `gateway_glue/routing.rs` (M3), `nodes/node_links.rs`, `nodes/node_hub.rs`, `nodes/reconcile.rs`, `nodes/pairing.rs` (M9), `scheduler/chains.rs` (M5), `scheduler/queue.rs`, `scheduler/launch.rs`, `scheduler/placement.rs` (which node and GPUs a job gets; not layer placement), `modelspec_analysis/memory.rs` (M5), `modelspec_analysis/layer_placement.rs` (M6), `storage_tasks.rs` (M3), `crash_reports.rs` (M6), `http/connect.rs`, `http/command_endpoints.rs`, `http/event_endpoint.rs`, `events/bus.rs`, `events/daemon_events.rs`, `indexing/run_tail.rs`, `indexing/daemon_log_replay.rs`, `commands/handlers/system.rs`, `commands/handlers/command.rs`, `commands/handlers/settings.rs`, `commands/handlers/token.rs`, `http/connect_json.rs`, `secrets.rs`, `secrets_file.rs`, `keychain.rs`; support bundle (M2-20, 6.7): `support_bundle.rs` (M2) with `open_regular_file` (M2), `check_bundle_path` (M2), `build_bundle` (M2), `bundle_failed_jobs` (M2), `failed_jobs_filter` (M2), `write_bundle_file` (M2), `write_bundle_file_with_link` (M2) (the link step given, for a filesystem without hard links), `BundleInputs` (M2), `BundleLimits` (M2), `BuiltBundle` (M2), `SkipReason` (M2), `PAUSE_BUNDLE_PARTIAL_WRITTEN` (M2), and `bundle_text.rs` (M2) with `clean_characters` (M2), `clean_log` (M2), `clean_json_entry` (M2), `clean_stderr` (M2), `CleanText` (M2), `redact_secret_fields` (M2), `is_secret_field_name` (M2), `redact_shapes` (M2), `holds_a_secret_shape` (M2) (whether a text still holds a rule 4 shape; the fuzz target and the tests check rule 4's output with it), `replace_home_folder` (M2), `reduce_traceback` (M2), `ReducedTraceback` (M2), `is_frame_line` (M2), `exception_type` (M2), `REDACTED` (M2), `DROPPED_LOG_FIELDS` (M2), `SECRET_FIELD_WORDS` (M2), `NO_TRACEBACK_LINE` (M2), the bundle's text rules |
| `rastai-cli` | `Mode` (with `Tunnel`, `NodeInit`; its words and `ALIASES` come from `rastai-core`), `OpenFlags`, `ServeFlags`, `LocalCommand`, `choose_mode`, `fixed_words_of` (the longest `CLI_MODE_WORDS` entry the leading words start with), `mode_words` (the words a mode's refusal names), `modes.rs`; `EXIT_OK` … `EXIT_ERRORED`, `exit_code_for_failure` (the first error decides: `RRS-C1xxx` is `EXIT_NOT_PERMITTED`, `RRS-C0001` and `RRS-C0002` `EXIT_USAGE`), `exit_code_for_job` (a job that failed from `queued` or `starting` is `EXIT_ERRORED`) (`exit_codes.rs`); `CliError` (the crate's one error enum, 12.2: `Usage`, `DaemonUnavailable`, `NotPermitted`, `Failed`), `usage_error`, `not_available_yet` (`RRS-C0010` for a mode whose task hasn't landed) (`error.rs`); the parser (`arguments.rs`): `parse_command_line`, `ParsedArguments` (`items`, `words_after_flags`, `global`), `GlobalFlags`, `CommandLineItem` (`Word`, `Flag`), `leading_words`, `shown_flag`; the daemon client (`daemon_client.rs`): `DaemonClient` (`socket_path`, `daemon_version`, `warnings`), `DaemonHealth`, `data_paths`, `ensure_daemon_running` (spawns `rastai serve --headless --json` detached in its own process group, in its data folder or the nearest folder above it that exists, never the CLI's working folder, and waits `DAEMON_LOCK_WAIT_SECONDS`), `read_health`, `list_commands`, `execute`, `open_event_stream`, `refusal_from_envelope`, `refusal_error`, `diagnostic_from_json`, `transport_diagnostic`; verbs (`verbs.rs`): `run_verb`, `find_verb`, `VerbOutcome` (`JobEnded` also carries `from_state`, the state the job left; `StreamEnded` (M3) arrives with the first stream command), `outcome_exit_code`, `outcome_diagnostics`, `closest_verbs`, `edit_distance`; `verb_arguments.rs`: `build_arguments_json`, `argument_fields`, `ArgumentField`, `FlagKind`, `kind_words`; `follow.rs`: `EventStream`, `open_job_events` (subscribed before `Execute`; a chunk that doesn't come within its timeout, `CHUNK_TIMEOUT_MS` for a verb, reopens it, and after every reopen the job is read again with `job.get`), `CHUNK_TIMEOUT_MS`, `follow_job`, `split_envelope`; `command_cache.rs`: `save_command_cache`, `load_command_cache`; `help.rs`: `run_help`; `local_commands.rs`: `run_local_command`, `LocalOutcome` (a local command's exit code and the problems it passed over, which the final line reports), `validate_files`, `run_rebuild_index` (takes `daemon.lock`, so `RRS-S0001` while a daemon runs, then `rebuild_index`); `serve.rs`: `run_serve`; `mcp_bridge.rs`: `run_mcp_bridge`; `open_ui.rs`: `run_open`, `open_browser_when_healthy`; `output.rs`: `OutputSettings`, `output_settings`, `print_result`, `print_line`, `print_text`, `print_document_report`, `print_final`; files `node_serve.rs` (M9), `node_init.rs` (M9), `tunnel.rs` (M9), `completion.rs` (M8), `node_check_update.rs` (L2); global flags `--json`, `--detach`, `--no-start`, `--node`, `--project`, `--set`, `--verbose`, `--dry-run`, `--idempotency-key`, `--arguments-json`, `--arguments-file`, `--help`; `doctor_bundle.rs` (M2) (M2-20, 15.4's `rastai doctor --bundle`): `rewrite_doctor_bundle` (M2), `bundle_file_name` (M2), `BUNDLE_FLAG` (M2); `rastai open --replace-older-daemon` (stop an older daemon with `system.shutdown`, take the database copies, start this version; the copies and the health watch arrive with the update flow, M6-E05) |
| `rastai-plugin` (M8) | `Provider`, `serve_provider`, `read_manifest`, `PluginSdkError` |
| `rastai-codegen` (dev) | bins `rastai-formats-codegen`, `rastai-catalog-codegen` (both take `--output <folder>`, which writes into another tree laid out like the repository, for `check-generated`), `rastai-names-codegen` (writes `schemas/names.json`, 12.6); schema keywords `x-rastai-stability`, `x-rastai-since-version` (in `schemas/commands/` and `schemas/events/`) and `x-rastai-kind` (in `schemas/commands/`) beside `x-rastai-cli-position`, and `x-rastai-secret` and `x-rastai-content` (in `schemas/commands/`, written only on the fields that carry them, M2-12). Library: `CodegenError` (the crate's one error type: a file and a sentence, no catalog code, because the catalog is what it generates), `codegen_error`, `find_repo_root`, `repo_root_from`, `write_if_changed`, `remove_unwritten_files`; catalog sources (`catalog_source.rs`): `read_catalog`, `CatalogSource`, `ErrorRecord`, `TermRecord`, `parse_error_file`, `read_error_codes`, `parse_terms_file`, `list_error_files`, `list_term_files`; owners (`catalog_ranges.rs`, contracts 10.1 as data): `CATALOG_PREFIXES`, `CatalogPrefix`, `CodeRange`, `split_code`, `find_prefix`, `find_range`; outputs: `write_catalog_rust`, `render_catalog_table`, `render_terms_table`, `render_generated_mod`, `write_catalog_javascript`, `render_catalog_javascript`, `write_catalog_python`, `render_catalog_python`, `constant_name`, `write_errors_reference`, `render_errors_reference`; shared text (`literals.rs`): `GENERATED_NOTICE`, `CATALOG_SOURCE_NOTE`, `FORMATS_SOURCE_NOTE`, `rust_string_literal`, `json_string_literal`, `severity_word`; the `--output` option (`output_root.rs`): `read_output_root`, `OUTPUT_FLAG`, `EXIT_USAGE`. Formats sources: `CommandDescription` (`command_id`, `title`, `kind`, `stability`, `since_version`, `arguments_type`, `result_type`) and `command_descriptions` (`command_source.rs`: the rows of `rastai_core::commands::COMMANDS`, each with the type names `describe_arguments` and `describe_result` give); generated modules (`type_modules.rs`, one per schema id: `rastai.run_record/1` is `run_record`, an empty schema id is `shared`): `TypeModule`, `module_name_for`, `group_types_into_modules`, `module_of_type`, `referenced_type_names`, `holds_a_described_type`, `SHARED_MODULE_NAME`, `DESCRIPTIONS_SOURCE_FILE`. Event sources (12.6): `PayloadField`, `build_descriptor_set` and `payload_fields` (`descriptor_set.rs`: runs `buf build` for the descriptor set as JSON and reads a payload message's fields), `EventDescription` and `event_descriptions` (`event_source.rs`: the rows of `rastai_core::event_types::EVENT_TYPES` with their payload fields), `stability_word` (`command_source.rs`, shared by both). Formats outputs: `write_json_schema_files`, `document_schema_files`, `command_schema_files`, `event_schema_files`, `schema_index`, `SchemaFile`; `write_javascript_types`, `render_type_module`, `render_types_index`, `javascript_file_name`, `javascript_type`, `jsdoc_text`, `is_javascript_identifier`; `write_javascript_commands`, `render_javascript_commands` (each wrapper named by `rastai_core::commands::naming::javascript_wrapper_name`); `write_python_dataclasses`, `render_python_module`, `render_python_init`, `python_field_name`, `python_type`, `snake_case`; `write_commands_reference`, `render_commands_reference`. Names registry (`names_registry.rs`, 12.6): `NameRegistry`, `CompiledNames` (the names compiled into the crates it links: the core command and event tables, the CLI's fixed words, the type descriptions), `compiled_names`, `collect_names`, `render_names_registry`, `write_names_registry`; the migration reader (`sql_names.rs`): `SqlTable`, `read_migration_tables`, `apply_migration_sql` |
| `rastai-desktop` (`apps/desktop/src-tauri`) (M6) | package and binary `rastai-desktop`, `allow_navigation`, `open_second_window`, `DesktopError`; flags `--disable-dmabuf`, `--devtools`, `--open-url <url>` (debug builds only) |

**M2-16 names.** `rastai-node` gains `environments.rs` (the uv environments of node layout 7.6 and `EnsureEnvironment`, 4.4): `ensure_environment` (the RPC's work: plan, the per-folder lock, marker reuse, the leftover uv, the disk check, uv, the check, the marker), `list_environments`, `ready_environment_folder` (the folder a job runs in, only with a marker that holds the bundle's lock), `is_usable_named_environment` (8.1's rule for a named folder, the one place the node and the daemon's list of `<data>/envs/` ask: a uv-named folder only with its own marker), the pick: `pick_environment_id` (layout 7.6's table; `supported_amd_targets` is the rocm entry's list in `environments.json`), `EnvironmentChoice` (`environment_id`, and `reasons`: the `RRS-H0001`, `H4001` and `H4004` notes that say why), `usable_environment_ids`, `node_environment_choice`, `pick_for_bundle` (the node sets `HardwareProfile.backend` from it at start), options: `EnvironmentOptions` (`projects_folder`, the bundle's `envs/`; `uv_folders`, where uv is looked for; `uv_sha256`; `check_timeout`), `production_environment_options` (the bundle beside the executable, then `PATH`), `build_target`, `pinned_uv_sha256` (from `deps/engines/uv.json`), `EnvironmentLocks`, the readers of untrusted output: `read_bounded_line`, `printable_line`, `uv_line_step`, `uv_variables` (the allowlisted environment uv runs with, plus layout 7.6's variables), `read_check_result`, `parse_check_line`, `CheckLine`, `check_environment_output` (the one entry point of those readers for the `environment_output` fuzz target), `is_valid_environment_id`, `lock_hash12`, and the constants `CPU_ENVIRONMENT`, `CUDA13_ENVIRONMENT`, `CUDA126_ENVIRONMENT`, `ROCM_ENVIRONMENT`, `ENVIRONMENTS_CATALOG_FILE`, `CHECK_TIMEOUT_SECONDS` (300), `READY_MARKER_FILE`, `STATE_RESOLVING`, `STATE_DOWNLOADING`, `STATE_INSTALLING`, `STATE_VERIFYING`, `STATE_READY` (`EnvironmentProgress.state`), `UV_LINE_MAX_BYTES`, `MESSAGE_MAX_CHARACTERS`, `CHECK_OUTPUT_MAX_BYTES`. `NodeState` gains `environment_locks`; `JobOptions` gains `uv_environments` (`EnvironmentOptions`; `environments` stays, for the daemon's named folders and the tests). `NodeError` gains `FeatureNotAvailable` (RRS-H0003), `CapabilityMissing` (RRS-N0004), `UvUnusable` (RRS-H2001), `EnvironmentPlatformUnsupported` (RRS-H2002), `EnvironmentCheckFailed` (RRS-H2003), `EnvironmentSyncFailed` (RRS-H2004) and `EnvironmentPackageHashMismatch` (RRS-H2005); S3001 and S3002 come through `Store`. `rastai-core` gains `environment_sync_record_path`. Test-only code: `crates/rastai-node/tests/environments.rs` (a stand-in uv and python on a test `PATH`).

**M2-17 names.** `rastai-transport`'s `Sha256` (above) is the one hash type the downloader feeds a file through. `rastai-node` gains `hf_cache.rs` (the Hugging Face hub cache's layout, the lock path and the relative snapshot links: `repo_folder_name`, `repo_dir`, `blob_path`, `incomplete_path`, `snapshot_path`, `snapshot_link_target`, `ref_path`, `is_safe_relative_name`, `link_snapshot`, `write_ref`; the lock path is `rastai_core::paths::hf_lock_path`) and `downloads.rs` (the node-native download: `download_model`, `DownloadRequest`, `DownloadOptions`, `DownloadOutcome`, `RepoFile`, `RetryPolicy`, `production_retry_policy`, `production_hub`, `DownloadObserver`, `SilentObserver`, `LiveDownloadObserver`, `live_download_progress`, `HfTokenSource` (`download_model` takes it, so the token is never in `DownloadOptions`; M2-17 part 2 gives the `download` job one that asks `GetSecret`), `NoHfToken`, `offline_requested`, `LiveDownloadObserver::new`, `check_hub_answer`, the one entry point of the Hub's answer readers for the `hub_answer` fuzz target). `NodeError` gains the download variants that map to the codes 10.3 already lists (RRS-N3001, N3003, N3004, N3005, N3006, N3009, N3011 and N3013, and RRS-S3001 and S3002 through `Store`). Test-only code: `fixtures/hf-server/fake_hub.rs`.

**M2-17 part 2 names.** `rastai-node` gains `jobs/download_job.rs`, the node-native `download` job of 4.4: `DownloadJobOptions` (`hub`, `retry`, `lock_wait`, `lock_poll`, `token_renew_margin`; `JobOptions.downloads`), `production_download_job_options`, `launch_download_job`, `lost_with_node_outcome`, `DaemonTokenSource` (the job's `HfTokenSource`, which asks `GetSecret` for `hf_download`), `TransferEnd`, `DownloadStop` (a download's stop request, made with its record; `request`, `requested_signal`) and `DownloadJobOptions.token_retry_interval`. `downloads.rs` gains `HfTokenFuture` (what `HfTokenSource::hf_token` returns: the source may have to ask the daemon) and `offline_from_environment` (the `hf.offline` setting or `HF_HUB_OFFLINE`); `hub_client.rs` gains `get_secret`; `jobs/supervisor.rs` gains `finish_download_job`, `job_info_of`, `record_download_start`, `download_stop_of`, `close_download_stop`, `job_may_ask_for_secret` and `JobRecord.download_stop`. `NodeState.live` is shared (`Arc<LiveHub>`) so a download's observer can hold it. Test-only code: `crates/rastai-node/tests/download_job.rs`, the fake Hub's `FakeFile.stalls_at_drop`, and the stand-in daemon's `SecretAnswer`, `answer_get_secret`, `fail_get_secret_calls` and `secret_requests` in `tests/common/mod.rs`.

**M2-18 names.** `rastai-server` gains the secret stores (8.5): `keychain.rs` (`Keychain`, the trait with only what `keyring::Entry` offers: read, write and remove one name; `KeychainFailure` (`Locked`, `AccessDenied`, `PlatformError` (refusals), `NotAnswering`, `NoService`, `NotWiredIn` (unavailable), each giving its fixed `reason` word, with `is_refusal` and `is_unavailable`); `OsKeychain`, the production keychain, which answers `NotWiredIn` until issue #322 wires a store in; `KEYCHAIN_SERVICE`; the 10.3 `{reason}` words `REASON_LOCKED`, `REASON_ACCESS_DENIED`, `REASON_PLATFORM_ERROR`, `REASON_NOT_ANSWERING`, `REASON_NO_SERVICE`, `REASON_NOT_WIRED_IN`), `secrets_file.rs` (ring's one wrapper file: `FileSecrets`, whose Debug prints names only, `read_file_secrets`, `write_file_secrets`, `SECRETS_READ_LIMIT` (16 MiB, the largest `secrets.enc` a read accepts and a write may make), and RRS-S4006's `{reason}` words `REASON_IO_ERROR`, `REASON_KEY_MISSING`, `REASON_DAMAGED`, `REASON_AUTHENTICATION_FAILED`) and `secrets.rs` (`SecretStores`, `new_secret_stores`, `replace_keychain` (a test seam: tests/secrets.rs puts a fake keychain in), `get_secret` (a caller that needs the value), `get_optional_secret` (one that can go on without it; a refused or damaged file comes back as `OptionalSecret`'s warning), `OptionalSecret`, `set_secret`, `delete_secret`, `preview_delete_secret` (a dry-run delete's answer), `list_secrets`, `SECRET_VALUE_LIMIT_BYTES` (64 KiB), `SECRET_NAME_LIMIT_BYTES` (128), `SecretWritten`, `SecretDeleted`, `SecretListing`, `KEYCHAIN_STORE`, `ENCRYPTED_FILE_STORE`, `HF_TOKEN_ACCOUNT`); `Server` fields `secrets` and `hf_hub` (the Hub `hf.*` asks: huggingface.co, or a test's fake); `ServerError` variants `KeychainReadRefused`, `KeychainDeleteRefused`, `KeychainNotAnswering`, `KeychainWriteRefused`, `SecretFileTooOpen`, `SecretFileUnusable`, `SecretWriteFailed` (RRS-S3005), `SecretDiskFull` (RRS-S3002), `SecretArgumentInvalid` (RRS-C0002); `answer_get_secret`, `GET_SECRET_LIFETIME_SECONDS` and RRS-S4007's `{reason}` words `REASON_UNKNOWN_PURPOSE`, `REASON_PURPOSE_NOT_ALLOWED`, `REASON_UNKNOWN_JOB`, `REASON_JOB_NOT_RUNNING`, `REASON_OTHER_NODE` (`nodes/node_hub.rs`); the handlers `secret_set`, `secret_delete`, `secret_list`, `hf_login`, `hf_license_check` in `commands/handlers/system.rs`. `rastai-node` gains `hf_account.rs`, the Hub calls the daemon makes in-process (platform flow 1.4): `HubEndpoint`, `HubLicense` (with `probe_file`, the file the license probe asks for), `HUB_ANSWER_LIMIT_BYTES` (4 MiB), `hf_whoami`, `read_hub_license`, `probe_license_access`, `license_page_link`, `HF_WHOAMI_PATH`, `HF_LICENSE_PROBE_FILE`, `HF_MODEL_PAGE_PREFIX`, `HF_API_EGRESS_PURPOSE`; `NodeError` gains `HfTokenRejected` (RRS-N3007), `HubUnavailable` (RRS-N3014) and `HubApiRedirect` (RRS-N3015, `CODE_HUB_API_REDIRECT`). `rastai-core` gains `secrets_key_path` (15.8's `secrets.key`).

**M2-19 part A names.** `rastai-core`'s `proto_json.rs` gains `diagnostic_to_json` (now public), `diagnostic_from_json`, `download_finished_to_json` and `download_finished_from_json`, the pairs a final download's `job.json` holds (4.4, 8.4). `rastai-node`'s `JobFile` gains `last_error` and `download_finished`; `jobs/supervisor.rs` gains `adopt_ended_download` and makes `ENDED_JOBS_KEPT` public (the bound on the final downloads a restart enters); `downloads.rs` gains `DownloadRequest.commit` and `DownloadOutcome.license`, `gated` and `fetched_every_file`; `hf_account.rs` gains `LICENSE_LIMIT_BYTES` (256), `gated_from_answer`, `license_from_answer` and `clean_license` (control characters and bidirectional overrides removed, then the cut; the daemon cuts a node's payload again with it); `NodeError` gains `HubCommitMismatch` (RRS-N3016) and `HubAnswerRefused` (RRS-N3017, the listing checks that were RRS-N3001). Test-only code: the fake Hub's `list_every_repository_at`.

**M2-19 part A2 names.** `rastai-core`'s `paths.rs` gains `JOB_SPEC_FILE` and `run_job_spec_path` (`runs/<run_id>/job_spec.json`, 8.4). `rastai-store`'s `index/runs.rs` replaces `UPSERT_JOB_STATE` with `UPDATE_JOB_STATE` and `INSERT_JOB_STATE` (8.2, "Job rows without a run row"); the new `index/models.rs` holds `ModelRow`, `DownloadedModel`, `UPSERT_DOWNLOADED_MODEL`, `upsert_downloaded_model`, `get_model` and `list_models`; `indexer.rs` gains `index_download_finished`; `rebuild.rs` gains `has_run_record`, `rebuild_download_job`, `read_job_spec_bytes`, `download_spec_from_bytes` and `JOB_SPEC_READ_LIMIT`. `rastai-server` gains `scheduler/downloads.rs`: `DOWNLOAD_KIND`, `DOWNLOAD_RESEND_LIMIT` (3), `JOB_SPEC_READ_LIMIT_BYTES`, `DOWNLOAD_SIZE_LIMIT_WITHOUT_PLAN` (2^50), `PlannedDownload`, `DownloadPlans` (`Scheduler.downloads`), `write_download_spec`, `read_download_spec`, `submit_download`, `DownloadIdentity`, `download_identity`, `downloads_overlap`, `live_matching_download`, `download_is_held`, `check_download_finished`, `record_download_finished`, `resubmit_lost_downloads`, `Resubmission` and `resubmission_for`; `nodes/node_links.rs` gains `NodeLink.jobs_listed`, `link_is_ready_for_launches`, `nodes_waiting_for_job_list` and `mark_jobs_listed`; `nodes/reconcile.rs` gains `list_jobs_of_waiting_nodes`, `record_download_stopping` and `CANCELLED_BEFORE_THE_END_REASON`; `scheduler/queue.rs` makes `queued_job_row` public and gains `Scheduler.job_in_launch`, `set_job_in_launch`, `job_is_in_launch`, `JobInLaunch` and `mark_job_in_launch` (a queued download whose `StartJob` is in flight is starting for `GetSecret`, 4.9: the node's job asks at once, before the daemon has recorded the answer; the mark is cleared when dropped); `scheduler/downloads.rs` also gains `plan_of_run` (`DownloadPlans` is keyed by run id and forgets a run's plan once the run is over). Test-only code: `crates/rastai-server/tests/download_jobs.rs`.

**M2-19 part A3 names.** `rastai-node` gains `models.rs` (`INSPECTABLE_OVERHEAD_PERCENT`, 15, and `inspectable_vram_bytes`, the one overhead rule of 6.6 and layout 7.8) and `hf_cache_reads.rs`, the cache reads of `model.list` and `model.inspect` (6.6): `MAX_REPOSITORY_FOLDERS` (10,000), `MAX_SNAPSHOTS_PER_REPOSITORY` (256), `MAX_ENTRIES_PER_SNAPSHOT` (4096), `SCAN_ENTRY_BUDGET` (1,000,000), `REF_READ_LIMIT_BYTES` (64), `SKIPPED_REASONS_KEPT` (16), `is_repository_id`, `is_commit`, `is_revision`, `repository_of_folder`, `open_cached_entry` (the cache link rule), `open_regular_file` (`O_NOFOLLOW`, then a regular file by its open handle), `read_ref_commit`, `SnapshotSummary`, `CacheScan`, `scan_cache` and `scan_cache_within`; `downloads.rs` makes `RepoListing` (with the new `license_link`, from `cardData.license_link`, `CARD_LICENSE_LINK_KEY`) and `bytes_still_needed` public; `hf_account.rs` gains `read_download_listing` (the plan's one Hub request), `license_url_of` and `LICENSE_URL_LIMIT_BYTES` (2048); `jobs/download_job.rs` makes `hub_cache_root` public. `rastai-server` gains `commands/handlers/model.rs` (`list` and `download`, with `MAX_LISTED_MODELS` (10,000), `FILE_NAME_LIMIT_BYTES`, `HubToken`, `download_plan`, `check_license`, `submit_or_match` and `download_job_spec`) and `commands/handlers/model_inspect.rs` (`inspect`, with `FAMILY_TABLE_JSON` (the embedded `fixtures/models/families.json`), `MAX_CONFIG_BYTES` (4 MiB), `MAX_WEIGHT_INDEX_BYTES` (64 MiB), `MAX_WEIGHT_FILES` (512), `MAX_INSPECTED_HEADER_BYTES` (256 MiB), `HeaderBudget`, `FamilyTable`, `FamilyRow` and `gpu_fits`); `daemon.rs` gains `DaemonOptions.hf_hub` (tests only: the fake Hub the daemon and its embedded node send every Hub request to), `job_options_with_hub` and `use_hub_of_options`; `commands/handlers/system.rs` makes the license check's helpers crate-visible for `model.download`. `rastai-cli`'s `serve.rs` gains `TEST_HF_HUB_VARIABLE` and `test_hf_hub` (`RASTAI_TEST_HF_HUB`, 15.9). Test-only code: `crates/rastai-server/tests/model_commands.rs`, the kill -9 row `tests/crash/tests/kill_matrix/daemon_kill_mid_download.rs` with `FakeHubTarget` and `DaemonProcess::start_with_hub`, and `python/rastai_models/tests/test_family_table.py`. Review round 1 adds, in `hf_cache_reads.rs`, `is_real_folder` (a folder by `symlink_metadata`: the repository folder, `snapshots`, a commit folder and every folder a snapshot file name passes through), `SNAPSHOT_FILE_NAME_LIMIT_BYTES` (1024), `is_snapshot_file_name` and `open_snapshot_file` (a name from outside, such as an index's shard, checked before any open), with `O_NONBLOCK` beside `O_NOFOLLOW` in `open_regular_file`, and `scan_cache_within` takes the per-snapshot entry bound; in `model.rs`, `ListedSnapshot` and `listed_snapshots` (sort, cut and `RRS-C0011` before the index is asked); in `model_inspect.rs`, `TopLevelWeights`, `top_level_weight_files` and `shown_name` (a name from the cache in a message, through node `environments.rs`'s `printable_line`).

**M2-19 part B names.** `rastai-node`'s `environments.rs` gains `environment_folder` (moved from `jobs/supervisor.rs` and made public: the one rule of 4.4 "Which folder runs an id's jobs"), `developer_folder`, `folder_name_bytes`, `bundle_environments`, `named_environment_info` and `missing_environment_info`; `list_environments` now answers `GetHardwareResponse.environments` (one entry per id, ready or not) and `is_usable_named_environment` is false for every uv-shaped name; `PYTHON_JOB_KINDS` (`jobs/supervisor.rs`) is made public for the daemon's hold. `rastai-core`'s `proto_json.rs` gains `environment_info_to_json`. `rastai-server` gains `commands/handlers/system_env.rs` (`hardware`, `env_list`, `env_install`, `install_plan`, `known_node_id`), `scheduler/daemon_tasks.rs` (`DAEMON_TASK_KIND`, `DaemonTasks`, `DaemonTaskStart`, `new_daemon_tasks`, `start_environment_install`, `run_daemon_tasks`, `cancel_daemon_task`, `fail_leftover_daemon_tasks`), `scheduler/environment_holds.rs` (`EnvironmentHolds`, `PassEnvironments`, `EnvironmentLook`, `CODE_ENVIRONMENT_NOT_READY`, `job_is_held_for_environment`, `keep_holds_of`, `may_launch`, `environment_look`), `Scheduler.environment_holds` and `Scheduler.daemon_tasks`, `ensure_environment_on_node` (`nodes/node_links.rs`), `record_daemon_task_move` (`nodes/reconcile.rs`), the now public `job_spec_of` (`scheduler/launch.rs`), `embedded_job_options` and the tests-only `DaemonOptions.uv_environments` (`daemon.rs`, like `hf_hub`: no flag or setting sets it); the test file `crates/rastai-server/tests/system_commands.rs`. Review round 1 adds `LiveInstall`, `reserve_install`, `end_ready_install`, `end_without_info` and `ends_ready` (`scheduler/daemon_tasks.rs`), `pass_answer` (`scheduler/environment_holds.rs`), `check_backend` (`system_env.rs`), `Scheduler.tick_seconds` with the tests-only `DaemonOptions.scheduler_tick_seconds`, `test_bundle_environments` (`daemon.rs`, read by a debug `rastai serve` through `RASTAI_TEST_UV_BUNDLE`, 15.9), and the kill -9 row `tests/crash/tests/kill_matrix/daemon_kill_mid_env_install.rs`. Review round 2 adds `Reservation`, `live_install_of` and `forget_install` (`scheduler/daemon_tasks.rs`; `DaemonTasks.installs` becomes a tokio lock held across the new job's row write), `TEST_UV_BUNDLE_VARIABLE` and `test_uv_bundle_folder` (`rastai-cli`'s `serve.rs`), and the crash support's `DaemonProcess::start_with_uv_bundle` (`tests/crash/tests/kill_matrix/daemon_process.rs`). Review round 3 adds `DaemonTasks.handed_to_loop` and `installs_handed_to_loop` (`scheduler/daemon_tasks.rs`).

**M2-12 names.** The area files `commands/secret.rs`, `commands/hf.rs`, `commands/model.rs` and `documents/plans.rs` (`rastai-formats`) hold the M2 types of 6.5 under their 6.4 rows; `commands/system.rs` gains the `system.hardware`, `system.env.*`, `system.doctor` and `system.bundle` types. The `describe_<type>()` functions of those types follow the rule of 4.1 and 6.2. `rastai-core` gains the rows of the 6.4 M2 commands (`commands/table.rs`) and of the 7.3 `download.*` and `egress.active` events (`event_types.rs`), with the private `M2_VERSION` constant and `m2_row` helper. `rastai-proto` gains the messages of 4.1, 4.4 and 4.9 (`SelfTestVerdict`, `EnsureEnvironmentRequest`, `EnvironmentProgress`, `EnsureEnvironmentEvent`, `GetSecretRequest`, `GetSecretResponse`, `DownloadProgress`, `DownloadFinished`, `EgressActive`). `rastai-core`'s `proto_json.rs` writes `SelfTestVerdict` and `Diagnostic` in the protobuf JSON mapping.

**M2-21 names.** `rastai-formats`' `commands/system.rs` gains the `system.first_run.status` types of 6.5 (`SystemFirstRunStatusArgs`, `SystemFirstRunStatusResult`, `FirstRunStep`, with `describe_first_run_step` in `COMMAND_PART_TYPES`) and the private constants `FIRST_RUN_STEP_IDS` and `FIRST_RUN_STEP_STATES`; `documents/settings.rs`'s `SettingsInference` gains `small_model` (11.2). `rastai-core`'s `commands/table.rs` gains the row (6.4) and `proto_json.rs` writes and reads `HardwareProfile.notes` (4.1). The handler, the node's notes and the default values are M2-21's code part.

### 15.2 Python names by package

| Package | Names |
|---|---|
| `rastai_formats` | `rastai_formats.generated` (`generated/<module>.py` and `__init__.py`, written by `rastai-formats-codegen`, one module per schema id as in 15.1): one frozen keyword-only dataclass per described type (`SharedHeader`, ...) with `<type>_from_json` and `<type>_to_json` (`shared_header_from_json`); a JSON key that isn't a Python name is renamed (`$schema` is `schema`, a reserved word gets a trailing `_`: `from_`); an optional field is `None` when absent and left out by `to_json`. The wheel's functions, each a plain wrapper over `rastai_formats._native` that looks it up on every call: `read_document`, `load_model_spec`, `write_document`, `content_hash`, `hash_bytes`, `read_safetensors_header_length`, `check_safetensors_header` (which returns the accepted header parsed into a dict), and `FormatsValidationError` |
| `rastai_plugin` | `PluginRegistry` (`register(kind, name, implementation)`, `find(kind, name)`, `names(kind)`), `REGISTRY_KINDS` (the manifest keys); `PluginHost` (the command-handler view; its calls `execute_command`, `put_blob`, `get_blob` and `gateway_generate` arrive with their RPCs in M4 and M5); `WorkerHost(PluginHost)` (`register`; `job_file_path`, the job's `job.json`, from which a job reads what its entry isn't given; `resize_lease`, `tokenize_chat`, the sandbox calls and `resolve_model` arrive in M5, `list_tools` and `call_tool` in M7), `connect_worker_host` (reads `job_id`, `job_socket_path` and `worker_host_socket_path` from `job.json` and the token from `RASTAI_JOB_TOKEN`); `JobEvents` (`emit_durable`, `emit_ephemeral`), `JobControl` (`preempt_requested`, `stop_requested`, `cancel_requested`, `checkpoint_requested`, `paused`, `step_budget`; SIGTERM sets only `preempt_requested`), `PluginError`; base classes `Recipe` (with `restore_state`), `Metric` (with `prepare(EvalContext)`), `Sampler` (M3), `Lens` (M4), `SaeLoader` (M4), `Converter` (M5), `BenchmarkLoader` (M5), `DataSource` (M5), `NodeType` (M6), `Importer` (M6), `Exporter` (M6), `RewardFunction` (M7); the plain types of `types.py`: `TrainingContext`, `Batch`, `StepResult`, `EvalContext`, `EvalCase`, `ModelOutput`, `MetricResult`; `manifest.py`: `read_manifest` (through the `rastai_formats` wheel; a document whose `type` isn't `rastai.plugin` is `RRS-P0001`), `manifest_ids`, `ID_FIELD_BY_KIND`; `module_loader.py`: `load_plugin_module` (a `python.module` that isn't an absolute dotted module name is `RRS-P0001`; import, `register()` into a new registry, names compared with the manifest: `RRS-P0103`); `reply_ok` (M4), `reply_with_jobs` (M4), `reply_error` (M4), `unknown_command` (M4) (they build `CommandReply`, which arrives with `HandleCommand`); module convention `register(registry)` and `handle_command(call, host)` (M4); `rastai_plugin.testing.TestHost` (M8), `RecordingEvents` (M8); `rastai_plugin.catalog` (`catalog/generated.py`, written by `rastai-catalog-codegen`: the frozen dataclasses `CatalogEntry` and `TermEntry`, the tuples `CATALOG` and `TERMS`, and one constant per code named after it, `RRS_E1003`; the lookup `find_catalog_entry` in `catalog/__init__.py`) |
| `rastai` (SDK) (M4) | `load`, `observe`, `log`, `connect` (returns a `DaemonClient` with `execute(command_id, arguments)`; "Copy as Python" and macros use it), `init`, `finish`, `config` (the wandb-compatible tracking surface), `Design`, `RastaiError`; facades `rastai.runtime`, `rastai.data`, `rastai.lens`, `rastai.train` (re-exports only); re-exported engine functions `load_model_by_ref`, `next_token_log_probs`, `kl_divergence`, `load_feature_labels`, `search_feature_labels`, `read_dataset`, `load_tokenizer`, `count_tokens`; `python/rastai/public_api.txt` (the public-name snapshot); offline spool `./rastai-runs/<run_id>.jsonl` |
| `rastai_worker` | `python -m rastai_worker run --job-file`, `plugin --plugin <id> --job-file`, `rank --job-file --rank <n>` (M1), `python -I -m rastai_worker check` (M2) (one JSON line on stdout and nothing else: on success, exit 0 and `{"format_version": 1, "python_version", "torch_version", "backend" (`cpu`, `cuda` or `rocm`: what torch was built for), "backend_version" (the CUDA or HIP version, empty on CPU), "visible_devices" (the names of the GPUs torch sees, in index order)}`; on failure, exit 1 and `{"format_version": 1, "error": "<reason>"}`. The node reads it strictly: one line, exactly these keys, text values at most 200 characters, at most 64 devices; anything else is `RRS-H2003`, and so is a `cuda` or `rocm` environment whose check sees no GPU); `__main__.py`: `main` (thin: parse, then run the mode); `arguments.py`: `parse_arguments`, `WorkerArguments` (a wrong command line is `RRS-J2001`; `job_file` is `None` in check mode), `MODE_CHECK`; `check.py` (M2-16): `run_check` (prints the check line and returns the exit code), `check_line`, `torch_backend`, `visible_devices`, `failure_line`, `CHECK_FORMAT_VERSION`, `MAX_TEXT_CHARACTERS`, `MAX_DEVICES`; `launch.py`: `run_job_process` (the start order: control, job.json, entry, event log, WorkerService, Register, entry under the edge), `run_launched_job`, `job_token_from_environment`, `with_vram_lease` (M2) (the lease applied under the edge, before the entry); `job_file.py`: `WorkerLaunch` (`event_log_path`), `read_job_file` (a bad job.json is `RRS-J2001`); `worker_server.py`: `WorkerServer`, `start_worker_server`, `stop_worker_server`, `WORKER_PROTOCOL_VERSION` (every call without the job token is refused as UNAUTHENTICATED); `host_connection.py`: `connect_to_host`, `register_with_retry`, `HostWatcher` (registers again when `worker-host.sock` is replaced), `REGISTER_TIMEOUT_SECONDS`, `HOST_RECONNECT_TIMEOUT_SECONDS`; `live_stream.py`: `LiveStream` (`put`, `read`, `close`), `LIVE_STREAM_CAPACITY`; `job_events.py`: `WorkerJobEvents` (the `JobEvents` over the log and the live stream); `control.py`: `install_control`, `apply_control_action`, `job_is_ending`, `wait_for_resume`; `diagnostics.py`: `run_entry_with_diagnostics` (the one writer of the final `run.state_changed`), `diagnostic_from_error`, `NEVER_RESUMED_KINDS` (M2) (a preempted job of these kinds is recorded `cancelled`, still exit 75); `exit_codes.py`: `EXIT_OK`, `EXIT_FAILED`, `EXIT_BAD_LAUNCH`, `EXIT_CANCELLED`, `EXIT_EVENT_LOG_UNWRITABLE`, `EXIT_EVENT_LOG_LOCKED`, `EXIT_PREEMPTED` (9.1); `dispatch.py`: `JOB_ENTRIES` (job kind to `<module>:<function>`), `find_job_entry`, `LAUNCH_CHECKS` (M2) (job kind to the `<module>:<function>` that refuses a launch before the log, exit 2), `run_launch_check` (M2); `plugin_module.py`: `run_plugin_process`; `event_log.py`: `EventLogWriter` (`append`, `flush_if_due`, `sync`, `close`, `truncated_tail_bytes`; opening it creates a missing log, takes the `flock`, cuts a torn tail and writes `events.log.reserve`), `pause_for_full_disk`, `encode_frame`, `find_end_of_whole_frames` (the Rust reader's verdicts, ported), `current_unix_ms` (the writer's clock), `read_log_records` (M2) (the whole records of a log, read only, for a follow-up launch); `event_payloads.py`: `payload_from_dict`, `job_spec_from_dict` (job.json's `job_spec`), `WORKER_EVENT_PAYLOAD_FIELDS` (the event types a worker emits), `encode_message` (prost's bytes: map entries in key byte order, a default map key or value left out), `decode_event_record`; `errors.py`: `WorkerError`; `jobs/train.py`: `run_job` (the `train` kind's entry: job.json through `WorkerHost.job_file_path`, `TrainJobArgs` and `SettingsCheckpoint` from the `JobSpec`, 4.4), `read_train_job_arguments`, `read_checkpoint_policy`, `training_settings`, `new_recipe` (a recipe no one registered is `RRS-T0002`), `training_device` (sets `CUBLAS_WORKSPACE_CONFIG` before CUDA starts for a GPU run), `resume_run`, `train_until_done`, `pause_for_full_checkpoint_disk` (a checkpoint's `RRS-T2001` pauses the run until `RESUME`, 9.5); `pause_points.py` (the worker's half of the kill -9 tests' `RASTAI_TEST_PAUSE_AT` hook, 15.9; M1-48): `pause_at`, `is_pause_point`, `TEST_PAUSE_VARIABLE`; `proto_convert.py` (M3), `hardware_fingerprint.py` (M2): `hardware_fingerprint` (M2) (4.1's sources), `ComputeSettings` (M2) (the four fields a job decides: dtype, quantization, attention kernel, seed); `vram.py` (M2) (visible order is ascending physical index): `apply_vram_lease` (M2) (8.4; a cap that can't be set is `RRS-H3008`), `check_vram_leases` (M2) (a bad entry is `RRS-J2001`, exit 2), `VramLease` (M2); `jobs/doctor_selftest.py` (M2): `run_job` (the `doctor_selftest` kind's entry, 4.4), `check_launch` (M2) (arguments, `HSA_OVERRIDE_GFX_VERSION`, or a run log that already holds a final run state of the job, is `RRS-J2001`, exit 2, before the log opens), `run_self_test` (M2) (one launch, with a backend and a plan), `SelfTestPlan` (M2) (the sizes and the budget; a test may shrink them), `SELF_TEST_BUDGET_SECONDS` (M2), `MATRIX_SIZES` (M2), `TOLERANCE_BY_DTYPE` (M2), `SELF_TEST_SEED` (M2), `SELF_TEST_MODEL_CONFIG` (M2), `SELF_TEST_PROMPT_TOKEN_IDS` (M2), `UNSUPPORTED_DTYPE_ERRORS` (M2), `VERDICT_PRECEDENCE` (M2); the follow-up launch rule of 4.4; `jobs/self_test_backend.py` (M2): `SelfTestBackend` (M2) (every device call of the self-test, so a fake GPU can stand in), `TorchBackend` (M2) (torch's CUDA or HIP devices, timed with events; `device_type` `cpu` runs it on the CPU for the tests) |
| `rastai_models` | `SafetensorsFile` (`names`, `shape` (a tensor's shape from the accepted header, no bytes read), `load`, `metadata`, `close`; a context manager whose header the wheel's `read_safetensors_header_length` and `check_safetensors_header` accepted before any tensor byte is read; a refusal raises `ModelError` with the wheel's own `RRS-E60xx` code), `write_safetensors` (sorted names, header padded with spaces to 8 bytes, string-only metadata, written under `<name>.partial`, synced, renamed, folder synced), `sync_folder` (makes a folder's renames durable; Windows needs no sync), `SAFETENSORS_TORCH_DTYPES` (each dtype name the wheel accepts with its torch dtype), `read_checked_header`, `model_error_from_refusal` (`errors.py`: a wheel refusal as a `ModelError` with the same code), `shown_path` (`errors.py`, M2-07: a path in a message, whole, with its control characters escaped), `shown_text` and `MAX_SHOWN_CHARACTERS` (`errors.py`, moved from `families/family.py` in M2-07 so `io/` doesn't depend on `families/`: an untrusted string in a message, escaped and cut), `io/safetensors_reader.py` (tensor bytes after the wheel's header check), `io/safetensors_writer.py`; `Family` (M2), `find_family` (M2), `import_hf_config` (M6), `import_onnx` (M6), `import_exported_program` (M6), `ImportResult` (M6), `ImportReport` (M6), `check_import_limits` (M6), `mark_unsupported_features_opaque` (M6), `check_weight_names` (M6), `read_cached_headers` (M6); `compile_model`, `init_weights` (one CPU `torch.Generator` from the seed, values drawn in float32 in graph order, then cast), `bind_weights` (`bind_weights(model, weight_files, family=None, device=None)`; strict: RRS-M2002, RRS-M2003, RRS-M2004 before any value is copied; the model carries its spec, so it takes none; `family` a `Family`; a file name its `parameter_name` maps to None is RRS-M2003), `BindReport` (`parameter_names`, `value_count`), `smoke_forward` (M6), `SmokeResult` (M6), `load_compat_module` (M6), `CompiledModel` (`graph_steps`, `op_modules`, `run_steps` (every node's output by node id), `graph_parameters` (each parameter by graph path, `<node_id>.<name>`, the tensor names of weight files)), `compiler/` (`compile.py`, `graph_order.py` (`order_graph`, `GraphStep`, `StepInput`), `op_table.py` (`OP_MODULE_CLASSES` keyed by (op, variant), `NO_VARIANT`, `find_op_module_class`, `implemented_ops`), `compiled_model.py`, `weights.py`, `train_modes.py` (`apply_train_modes`)), `blocks/` (`op_module.py` (`OpModule` with `init_parameters`), `embedding.py`, `convolution.py`, `linear.py`, `basic_ops.py`, `heads.py`: the TextCNN ops of 5.3), `ForwardContext` (`forward_context.py`; its `caches` (a `CacheSet`) and `pass_tables` (the tables the attention layers share within one pass, empty for each pass `run_steps` runs) fields came with M2-04), `PointHook`, `DecodeReadout` (`observation.py`); `CAPTURE_NO_ATTENTION`, `CAPTURE_LAST_TOKEN_ATTENTION`, `CAPTURE_FULL_ATTENTION`, `CAPTURE_MODES`, `check_capture_mode` (`observation.py`); `KERNEL_SDPA`, `KERNEL_MATH`, `KERNEL_EAGER`, `KERNEL_NAMES`, `check_kernel_name`, `select_attention_kernel`, `sdpa_backend_pin`, `run_attention`, `eager_attention`, `eager_attention_weights` (`attention_kernel.py`); `ModelTraits`, `model_traits_of`, `MOE_OPS`, `ATTENTION_OP`, `LATENT_ATTENTION_VARIANT`, `SLIDING_ATTENTION_VARIANT`, `ALIBI_OP`, `ATTN_RES_OP`, `all_graph_nodes`, `is_attention_variant` (`model_traits.py`); `CompiledModel.point_names`, `CompiledModel.traits`, and `forward` and `run_steps` take the pass's `ForwardContext` as the keyword `context` (`compiler/compiled_model.py`); `apply_placement` (M6) (no planner); `export_onnx` (M6), `eject/` (M6) (`source_writer.py`, `loader_source.py`); `SessionPool` (M3), `DecodeSlot` (M3), `StaticDecoder` (M3), `DECODE_SLOT_COUNT` (M3) (2); `io/gguf_writer.py` (M5); `importers/onnx_proto/` (M6) (generated from `proto/third_party/onnx/onnx.proto`), `importers/torch_export` (M6) (live sessions only; `.pt2` files refused, `RRS-E7004`); M2-03 (decoder blocks, `blocks/`): `Attention` (`blocks/attention.py`, its `attend`, `rotate`, `pass_kernel_and_capture`, `attention_mask` and `split_heads`), `RmsNorm` (its `normalize`; `scale_after_cast` and `DEFAULT_SCALE_AFTER_CAST`, M2-07) and `LayerNorm` (`blocks/norms.py`), `rope_frequencies`, `rotary_angles`, `apply_rope`, `rotate_half`, `llama3_frequencies`, `yarn_frequencies`, `yarn_correction_range`, `yarn_correction_dim`, `linear_ramp`, `yarn_attention_factor` (`blocks/rope.py`), `FeedForward` (`blocks/feed_forward.py`), `ResidualAdd` (`blocks/residual.py`), `Unembed` with `bind_tied_weight` and `current_weight` (`blocks/unembed.py`), `fill_constant` and `OpModule`'s `node_path`, `sibling_points` and `observe_output` (`blocks/op_module.py`), `apply_attention_weights` and `group_query_heads` (`attention_kernel.py`), the decoder standard points `EMBEDDING_POINT`, `FINAL_NORM_POINT`, `ATTENTION_OUT_NAME`, `FEEDFORWARD_OUT_NAME`, `RESIDUAL_OUT_NAME`, `ATTENTION_NODE_NAME`, `ATTENTION_PATTERN_OUTPUT`, `LAST_TOKEN_ATTENTION_OUTPUT`, `HEAD_OUTPUTS_OUTPUT`, `ATTENTION_SIBLING_OUTPUTS`, `block_point`, `decoder_standard_points` and `attention_sibling_point` (`observation.py`); the six decoder entries of `OP_MODULE_CLASSES` (`compiler/op_table.py`); `CompiledModel.point_names` lists the attention siblings; M2-04 (KV caches, `caches/`): `KeyValueCache` (`write`, `write_at`, `keys`, `values`, `slot_positions`, `max_length`), `KeyValueView` (`keys`, `values`, `key_positions`, `layout`), `LAYOUT_PREFIX`, `LAYOUT_SLOTS`, `LAYOUT_RING`, `POSITION_AXIS`, `check_cache_room` (`caches/kv_cache.py`), `RingKeyValueCache` (`write`, `write_at`, `store`, `newest_position`, `keys`, `values`, `slot_positions`, `window_size`), `EMPTY_SLOT_POSITION`, `SLOT_AXIS` (`caches/ring_cache.py`), `CacheSet` (`caches`, `max_length`, `length`, `static_steps_pending`, `broken`, `cache_for`, `check_usable`, `check_room`, `check_rings_match_length`, `advance`), `build_caches`, `build_layer_cache` (`caches/cache_set.py`); `Attention`'s `store_keys_and_values`, `pass_mask`, `rotary_table` and `rope_settings`, with `position_mask`, `pass_query_positions`, `check_static_step`, `read_pass_table`, `keep_pass_table`, `ROTARY_TABLE`, `MASK_TABLE` and `POSITIONS_TABLE` (`blocks/attention.py`); `run_attention`'s `is_causal` (`attention_kernel.py`); `CompiledModel.run_steps` checks the caches before a pass (`check_usable`, and `check_room` for a dynamic one), advances them after a dynamic pass, marks them waiting for the session's advance after a static step and broken when a pass raises, and runs the graph in the private `CompiledModel._run_graph`; M2-05 (decoder graphs and loading): `expand_blocks`, `ExpandedGraph`, `output_path`, `BLOCK_OP`, `TWO_INPUTS_OP`, `copy_prefixes`, `body_output_id`, `check_unique_paths`, `check_instance_settings`, `INSTANCE_TRAIN_MODE`, `INSTANCE_OBSERVE` (`compiler/graph_order.py`: block instances stamped at `<instance>.<body node>` or, with `repeat`, `<instance>.<copy>.<body node>`; a path that two nodes share is `RRS-E2005`; an instance's `train_mode` other than `train` or `observe` false is `RRS-E2006` until the owner decides what they mean), `META_DEVICE`, `bind_tied_unembeds`, `tie_error` (a tied unembedding binds to the one embedding of its shape; none or several is `RRS-E2006`), `check_unique_names` and `refuse_repeated` (a parameter or observation point name two nodes share is `RRS-E2005`) (`compiler/compile.py`), `CompiledModel.prepare` (each op's per-device tables, then a `ValueError` for a meta tensor left or a tensor on another device; `resolve_device` turns an index-less `cuda` into the current CUDA device (`current_cuda_index`, `CUDA_DEVICE_TYPE`), so every tensor must be on that one device, `is_on_device`) and `CompiledModel.head_path`, `OpModule.prepare` (`Attention` and `Embedding` rebuild their buffers), `bind_weights`'s `family` (an object with `parameter_name` and `convert_tensor`) and `device` (a meta-built model's target) arguments, `TensorSource`, `state_dict_names`, `assign_tensors`, `load_all_tensors`, `check_dtype_kind` and `dtype_name` (only floating point converts to floating point, `RRS-M2004`; with a family, checked on what `convert_tensor` returns) (`compiler/weights.py`), `SafetensorsFile.release_pages` (a loaded tensor's mapped pages are given back; a refused release never hides a load's own error) and `SafetensorsFile.dtype`, `open_weight_files`, `close_weight_files`, `write_weight_files` (refuses, with a `ValueError`, a folder that already holds weight files: `refuse_folder_with_weights`, `is_written_weight_name`), `read_weight_index`, `open_shard`, `is_plain_shard_name`, `is_windows_device_name` (with `SUPERSCRIPT_DIGITS`: `COM¹`–`COM³` and `LPT¹`–`LPT³` too), `SINGLE_FILE_NAME`, `INDEX_FILE_NAME`, `MAX_INDEX_BYTES`, `MAX_SHARD_COUNT`, `MAX_SHARD_NAME_BYTES` (`io/weight_files.py`: `RRS-M2001`, `RRS-M2005`, `RRS-M2006`, `RRS-M2007`), `load_model` (`loading.py`; without a spec `RRS-M1001` until the families), `find_snapshot`, `hf_cache_folder`, `repo_folder_name`, `repo_id_of_snapshot` (M2-07: `<org>/<name>` for a snapshot folder), `is_plain_relative_name` (rastai-node's `is_safe_relative_name` rule, plus `:` and NUL refused) (`hf_cache.py`; `RRS-M2001`); `load_model_by_ref` (M3); M2-06 (families): `Family` (`name`, `model_types`, `build_spec`, `parameter_name` (a graph parameter path, or None for a name the family doesn't know), `convert_tensor`, `claims`), `CONFIG_FILE_NAME`, `MODEL_TYPE_KEY`, `MAX_CONFIG_INTEGER`, `MIN_CONFIG_NUMBER` and `MAX_CONFIG_NUMBER` (the range of a number field), `UNNAMED_MODEL` (how RRS-M1005 names a model when the caller gives no name), `config_unreadable`, `read_integer`, `read_positive_number`, `read_optional_positive_number`, `read_string`, `read_optional_bool`, `read_optional_object`, `read_present`, `positive_number`, `kind_name`, `shown_value` (any untrusted value in a message: a string through `shown_text`, anything else by its JSON kind), `unsupported` (RRS-M1005 naming the family and the model), `MAX_LAYER_COUNT`, `read_layer_count`, `MAX_HEAD_DIM` and `checked_head_dim` (an odd or larger head size is RRS-M1004), `MIN_ROPE_BASE`, `MIN_ROPE_FACTOR`, `MIN_ROPE_BAND_FACTOR`, `MAX_ROPE_BAND_FACTOR`, `read_rope_base`, `read_rope_factor`, `read_rope_band_factor` and `at_least` (5.3's RoPE ranges, mirrored: RRS-M1004), `ROPE_PARAMETERS_KEY` (transformers 5's layout, read since #343), `ROPE_TYPE_KEYS`, `read_rope_type` (no kind, or `rope_type` and `type` disagreeing, is RRS-M1004; its `where` names the object, #343), #343 (both RoPE layouts, resolved as transformers 5.17.0 resolves them): `ROPE_THETA_KEY`, `ROPE_SCALING_KEY`, `PARTIAL_ROTARY_FACTOR_KEY`, `ORIGINAL_MAX_POSITION_KEY`, `DEFAULT_ROPE_KIND`, `LINEAR_ROPE_KIND`, `LLAMA3_ROPE_KIND`, `ROPE_PARAMETERS_SHARED_KEYS` and `ROPE_KIND_KEYS` (the keys a RoPE object may hold, as transformers 5.17.0's validators name them; any other is RRS-M1005), `FULL_ROTARY_FACTOR`, `ResolvedRope` (one layer type's RoPE object as transformers resolves it: `values`, the `fields` they came from, `where`), `start_resolved_rope`, `default_resolved_rope`, `merge_rope_object`, `fill_rope_value`, `override_rope_value`, `resolved_kind`, `kind_field`, `resolved_field`, `check_rope_object` (one written RoPE object: kind, a kind left out being `default`, keys, `partial_rotary_factor`; an empty one is RRS-M1004), `read_rope_scaling` (an empty `rope_scaling` is absent), `check_no_null_base` (a top-level base of null is RRS-M1004), `check_full_rotation` (a `partial_rotary_factor` other than 1 anywhere is RRS-M1005), `written_rope_values` and `check_written_rope_values` (a value written where the resolution overrides or drops it with another is RRS-M1004), `read_resolved_rope`, `rope_settings` and `llama3_rope_settings` (the resolved object as RopeSettings, each field named where it came from) and `shown_setting`, `MAX_WEIGHT_ELEMENTS`, `DECODER_WEIGHTS`, `check_weight_sizes` and `check_decoder_weight_sizes` (a config whose sizes give one weight more than 2⁴⁰ values is RRS-M1004), `MAX_SHOWN_DIGITS` and `shown_number` (a whole number too long for a message, shown by its length), `read_spec_dtype`, `validated_spec`, `model_spec_document`, `decoder_graph` (the embedding, one block instance `blocks.<i>` per layer, the final norm and the unembedding in a chain), `node`, `edge`, `layer_path`, `hf_parameter_name`, `is_plain_layer_number` and `HF_LAYER_PREFIX` (`families/family.py`: RRS-M1004; the parts every decoder family's spec and tensor names share, M2-07), `FAMILIES` and `find_family` (`families/registry.py`), `Gemma3Family`, `Gemma3Config`, `read_gemma3_config`, `read_score_scale` and `MIN_SCORE_SCALE`, `MAX_SCORE_SCALE` (contracts 5.3's range; RRS-M1004 outside it), `check_supported`, `unsupported` (family.py's, naming gemma3), `read_layer_kinds`, `Gemma3Rope`, `read_gemma3_rope`, `read_rope_parameters_entries`, `resolve_gemma3_rope`, `entry_where`, `SLIDING_ROPE_BASE_KEY`, `FULL_ROPE_KINDS`, `SLIDING_ROPE_KINDS`, `ROPE_SCALING_KINDS` and `DEFAULT_ROPE_FIELD` (#343: each layer type's RoPE as transformers resolves it), `spec_document`, `gemma3_parameter_name`, `HF_TOP_LEVEL_NAMES`, `HF_LAYER_NAMES`, `SLIDING_BLOCK` (`sliding_layer`), `FULL_BLOCK` (`full_layer`), `SUPPORTED_NORM_EPSILON` (`families/gemma3.py`: each layer a block instance `blocks.<i>` of the `sliding_layer` or `full_layer` body; RRS-M1004, RRS-M1005), M2-07 (the Llama family): `LlamaFamily`, `LlamaConfig`, `read_llama_config`, `check_supported`, `check_only_value`, `unsupported` (family.py's, naming llama), `read_kv_head_count`, `read_head_dim`, `read_rope`, `resolve_llama_rope`, `check_one_rope_object`, `LLAMA_ROPE_KINDS`, `DEFAULT_ROPE_FIELD`, `DEFAULT_ROPE_THETA_FIELD` and `MAX_POSITIONS_KEY` (#343: the RoPE as transformers resolves it; `llama3_rope` became family.py's `llama3_rope_settings`), `spec_document`, `top_level_graph`, `layer_body`, `llama_parameter_name`, `HF_TOP_LEVEL_NAMES`, `HF_LAYER_NAMES`, `LAYER_BLOCK` (`decoder_layer`), `DEFAULT_ROPE_THETA`, `DEFAULT_TIE_WORD_EMBEDDINGS`, `SUPPORTED_PRETRAINING_TP`, `SUPPORTED_PARTIAL_ROTARY_FACTOR` and `SUPPORTED_ATTENTION_DROPOUT` (`families/llama.py`: model_type `llama`, each layer a block instance `blocks.<i>` of the one `decoder_layer` body; RRS-M1004, RRS-M1005), `read_model_config`, `model_display_name` (the name, escaped and cut, that RRS-M1001 and RRS-M1005 name the model by: the repository `<org>/<name>` for a Hugging Face cache snapshot, else the resolved folder's own name, M2-07), `family_for`, `MAX_CONFIG_BYTES` (`loading.py`: without a spec, the folder's config.json picks the family; RRS-M1001 when none claims it), `gelu_tanh` (`blocks/basic_ops.py`), `Attention.score_scale` and `qk_norm_attributes` (`blocks/attention.py`), and `run_attention`'s, `eager_attention`'s and `eager_attention_weights`' `scale` (`attention_kernel.py`) |
| `rastai_lens` (M4) | `LivePanelReadout`, `TensorRecorder`, `InterventionHook` (`interventions.py`: steering, feature edits, head ablation, expert overrides), `prefill_packets`, `SparseAutoencoder`, `load_feature_labels`, `search_feature_labels` |
| `rastai_data` | `TrainingExample`, `PreferencePair`, `LabeledExample`, `ImageExample` (M6), `PromptExample`, `tokenize_chat_rows` (M5), `epoch_order`, `make_loader`, `BatchLoader` (`next_batch`, `position`: the loader's part of `resume.json`'s `dataloader{}`; the trainer adds `dataset_hash` and `split`), `assign_split` (`splits.py`), `WordVocabulary`, `build_word_vocabulary`, `split_words`, `encode_text`, `UNKNOWN_ID` (0), `PADDING_ID` (1) (`word_vocabulary.py`, TextCNN's vocabulary without torchtext), `read_dataset` (M5), `decode_image` (M6) (`image_decode.py`), readers `readers/jsonl.py` (`read_jsonl_rows`), `readers/csv_reader.py` (`read_csv_rows`), `readers/parquet.py` (M5), `readers/image_folder.py` (M6), `readers/mysql_reader.py` (M5) |
| `rastai_train` | `loop.py`: `train`, `prepare_run` (`Recipe.prepare` once per job, then a resume's recipe and generator state), `train_from_current_step` (the loop on a prepared run; a checkpoint a full disk refused is written before the next step), `optimizer_step`, `preempt_at_step_boundary`, `TrainingOutcome` (`reason`: `completed`, `stopped`, `cancelled` or `preempted`; `step`; `checkpoint_folder`), `STEPS_BETWEEN_METRIC_RECORDS`; `context.py`: `build_training_context` (a fresh run from `TrainStartArgs`, the run id and folder, the resolved settings and the device), `TrainingSettings`, `CheckpointPolicy` (`checkpoint_settings`, the generated `SettingsCheckpoint` with every field filled; `every_steps`; `pinned_steps`), `checkpoint_policy` (fills what the settings leave out with the 11.2 defaults), `TrainingProgress`; `optimizer.py`: `build_optimizer`, `trainable_parameters`, `learning_rate_at`, `set_learning_rate`, `scheduler_state`, `check_scheduler_state`, `optimizer_state_tensors`, `restore_optimizer_state`, `SCHEDULE_NAME` (`warmup_cosine`); `checkpoints.py`: `write_checkpoint`, `checkpoint_folder`, `list_complete_checkpoints`, `find_latest_checkpoint`, `resume_from_latest_checkpoint`, `checkpoints_to_keep`, `remove_unkept_checkpoints`, `checkpoint_file_hashes`, `new_generated_id` (8.6 ids for `ckpt_` and `doc_`), `VALIDATION_LOSS_KEY`; `resume.py`: `load_resume_state`, `ResumePoint`, `write_resume_json`, `rng_state_tensors`, `restore_rng_state`; `errors.py`: `TrainError`, `train_error_from_refusal`; `recipes/__init__.py`: `FIRST_PARTY_RECIPES`, `register_first_party`; `recipes/classification.py`: `ClassificationRecipe`; `recipe_availability` (M5), `capability.py` (M5), `export_checkpoint` (M5), `kl_divergence` (M5), `distributed.py` (M5), `kernels/four_bit_linear.py` (M5) |
| `rastai_rl` (M5) | `PolicyServer`, `run_rl_training`, `RolloutBatch`, `import_harbor_tasks`, `rollout_manager.py`, `agent_loop.py`, `policy_server.py`, `rewards.py`, `peek.py`, `PEEK_EVENTS_PER_SECOND` |
| `rastai_eval` (M5) | `pass_at_k`, `bits_per_byte`, `fit_bradley_terry`, `elo_with_intervals`, `pairwise_verdict`, `diff_results`, `yaml_subset.py` (lm-eval-harness task subset) |
| error classes | `ModelError` (RRS-M), `LensError` (RRS-L), `DataError` (RRS-D), `TrainError` (RRS-T), `RlError` (RRS-R), `WorkerError` (RRS-J), `EvalError` (RRS-V), `RastaiError` (any code, SDK edge) |

### 15.3 JavaScript names by package

| Package | Names |
|---|---|
| `@rastai/formats` | `src/generated/<module>.js` (one JSDoc `@typedef` module per schema id, kebab-case: `run-record.js`, `shared.js`) and `src/generated/index.js`, written by `rastai-formats-codegen`; `src/index.js` re-exports them, so a type is named `import("@rastai/formats").SharedHeader`. Fields keep the JSON's snake_case; enums are string-literal unions; a protobuf field is a plain `object` whose doc names its message |
| `@rastai/catalog` | `CATALOG`, `TERMS` (arrays of entries), `CatalogEntry`, `TermEntry` (JSDoc `@typedef`s, fields in the catalog JSON's snake_case), all in `src/generated/catalog.js` from `rastai-catalog-codegen`; `src/index.js` re-exports them |
| `@rastai/client` | `DaemonClient`, `connectToDaemon` (`credential` option), `ConnectOptions` (`baseUrl`, `credential`, `useJsonWire`), `Credential` (`kind` `cookie` with `sessionKey`, or `bearer` with `token`), `CommandExecutor`, `ExecuteFunction` (both in `src/command-executor.js`), `execute`, `listCommands` (rejects on a transport failure with an `Error` whose `cause` is the Diagnostic), `ExecuteOutcome`, `ExecuteOptions` (both in `src/types.js`), `openEventStream`, `EventStream`, `EventStreamStatus`, `EventStreamHandlers` (`onEvent`, `onStatus`, `onResync`), `uploadBlob`, `blobUrl`, `readBlobBytes`, `readLoginCode`, `removeLoginCodeFromUrl`, `exchangeLoginCode` (returns the session key, kept in memory; the cookie credential sends it as `Rastai-Session-Key` on every non-GET request), `checkHealth`, `clientDiagnostic`; `src/generated/commands.js` (one typed wrapper per core command, exported alone as `@rastai/client/commands`); `MAX_BROWSER_UPLOAD_BYTES` (256 MiB); `@rastai/client/testing` (`src/testing/executor-contract.js`, for other packages' tests): `EXECUTOR_CONTRACT_CASES` (the shared table every `CommandExecutor` passes), `ExecutorContractCase`, `summarizeOutcome`; `src/testing/fake-daemon.js` (the tests' fake daemon, also exported alone as `@rastai/client/testing/fake-daemon` for `@rastai/plugin`'s host tests): `createFakeDaemon`, `FakeDaemon`, `fakeXmlHttpRequestClass`, `refusalError`, `UPLOADED_BLOB_HASH` |
| `@rastai/ui` | `UiMode`, `ModeProvider`, `useMode`, `AdvancedOnly`; `ThemeTokens`, `TypographyTokens`, `ThemeOptions`, `BuiltInThemeName`, `builtInTheme`, `applyThemeTokens`, `canvasColors`, `vizColors`, `LOCKED_TOKENS` (`tokens/locked.js`); `@rastai/ui/security` (`src/security/index.js`, the only export of `EgressBadge`, `TrustPrompt`, `PermissionList`, `SignedOutScreen`, `TokenConfirm` (DESIGN-03), the shell-only security UI, and their `ActiveEgress` prop type); `FieldSpec`, `FieldForm`, `ChartFrame` (M4), `DiagnosticView`, `useRenderer` (M4), `Renderer` (M4) (the `setColors` and `destroy` shape `useRenderer` takes); `Button`, `TextField`, `NumberField`, `Select`, `SelectOption`, `Checkbox`, `Table`, `TableColumn`, `Dialog`, `Toast`, `ToastEntry`, `showToast`, `dismissToast` (`components/show-toast.js`: the toast list as plain data the caller keeps), `CommandPaletteView`, `PaletteEntry`, `PanelChrome`, `ModeOverride`, `PanelMenuItem`, `StatePill`, `StateTone`, `SegmentedControl`, `SegmentOption`, `StatTile` (DESIGN-03: the design's inventory, ui-design.md 5.2); `@rastai/ui/styles/base.css`, `@rastai/ui/styles/components.css` (the page loads both once). Until `@rastai/canvas` and `@rastai/viz` exist (M4), the `CanvasColors` and `VizColors` typedefs are written once in `tokens/canvas-colors.js` and `tokens/viz-colors.js`; M4 moves each to its owner |
| `@rastai/plugin` | `PluginHost` (a `CommandExecutor`), `EventFilter`, `Contribution` (all three in `src/host-api.js`, JSDoc only), `PluginUi`, `Section`, `Panel`, `LensView`, `MetricView`, `SettingsPage`, `registerPluginUi`, `registeredPluginUi` (what an in-process UI registered, for the app's loader), `PluginHostProvider`, `usePluginHost`, `useQuery`, `QueryState`, `invalidateQueries` (refetches a host's watched queries; the app calls it after a resync), `useCommand`, `CommandState`, `createStore`, `useStore`, `Store`, `createLiveBuffer`, `pushItem`, `itemsSince`, `useLiveBuffer`, `LiveBuffer`, `loadDraft`, `saveDraft`, `clearDraft`, `pluginDiagnostic` (the Diagnostic for a catalog code, its message filled from the catalog: the SDK's own codes and the "not available yet" state, RRS-C0010, use it), `CommandForm`, `JobProgress`, `ModelPicker` (M3), `FileBrowser` (M3), `FileDrop` (M3), `createInProcessHost`, `HostServices` (what the app shares with each in-process host), `CORE_PLUGIN_ID` (`core`, the app's own sections), `createBridgeHost` (M8), `connectToHost` (M8), `createMockHost`, `MockHost`, `RecordedCall`; `src/testing/host-contract.js` (the shared host table, for this package's tests and the iframe guest's from M8): `HOST_CONTRACT_CASES`, `HostContractCase`, `HOST_CONTRACT_PLUGIN_ID`, `sampleBusEvent`; plugin codegen output `ui/src/generated/commands.js` (M8) |
| `@rastai/canvas` (M4) | `GraphRenderer` (`setColors`), `createGraphRenderer`, `GraphScene`, `CanvasColors`, `createGlyphAtlas`, `layoutLayered`, `attachInteraction`, `MAX_GRAPH_NODES` (50,000, measured) |
| `@rastai/viz` (M4) | `LineChart`, `BarChart`, `Heatmap`, `Histogram`, `Scatter2d`, `DataFlowView`, `VectorSpaceView` (each with `setColors`), `TableData`, `VizColors` |
| first-party UIs | `psychologyUi`, `evalUi`, `PacketStore`, `summarizeVerify`; `MAX_TOKENS_PER_STORE` (8192) |
| `@rastai/web` (`apps/web`) (M1) | `PanelFrame` (records `RRS-U1004` crashes), `StatusBar` (the egress badge), `macro-recorder.js`, `assistant-skills.js` (Phase 2, plan §10 row 45); `DRAFT_MAX_AGE_DAYS` (30) |

An export only the other files of its own package import (`@rastai/client`'s `STREAM_OPEN_GRACE_MS` or `isGateRefusalError`, say) is package-internal and isn't registered here, as a Rust `pub(crate)` item isn't; an export a package's `src/index.js`, a named entry point or another package uses is.

### 15.4 Desktop shell, CLI and HTTP details

- **Desktop:** app identifier `dev.rastai.studio` (until the domain is settled, section 14 row 8); the shell watches `daemon.lock` every 5 s and reruns `rastai open --print-url` when the daemon died; window geometry in `<config>/desktop-window.json`; when `$APPIMAGE` is set the CLI copies itself to `<data>/bin/rastai-<version>` and runs the daemon from there.
- **MIME types:** `application/vnd.rastai.model+json` (.rrsmodel), `application/vnd.rastai.harness+json` (.rrsharness), `application/vnd.rastai.data+json` (.rrsdata), `application/vnd.rastai.eval+json` (.rrseval), `application/vnd.rastai.replay+zip` (.rrsreplay), `application/vnd.rastai.plugin+zip` (.rrsplugin), `application/vnd.rastai.project+zip` (.rrsproj). The `.deb` registers them; AppImage doesn't self-register in the prototype.
- **`rastai tunnel <user@host>`:** runs `rastai token login-code create --json` on the box over SSH, opens `ssh -N -L` from a free local port in 47830–47839 to the box's `http_port`, and opens the browser at `http://127.0.0.1:<local port>/#login=<code>` (`RRS-N1009` when no port is free).
- **`rastai doctor --bundle [<path>]`** (M2-20): the CLI's one rewrite after the `doctor` alias: `system.bundle` with `path` made absolute, or `<working folder>/rastai-bundle-<yyyymmdd>T<hhmmss>Z.zip` (UTC) when no path is given (6.7). `rastai doctor` alone is `system.doctor`.
- **HTTP headers:** `Rastai-Client: <name>/<version>`; `Rastai-Session-Key: <64 lowercase hex>` on cookie requests other than `GET`/`HEAD` (3.2, ADR-0034 decision 10), the `session_key` field of the `POST /api/login` response body (3.3); `X-Rastai-Incognito: 1` on `/v1`. There is no plugin-principal header (`ExecuteRequest.acting_plugin_id` instead).
- **Release:** `release.json` and `release.json.sig` (signed release manifest with the compatibility-matrix row and package hashes); `rastai.previous` (the previous daemon binary kept for a headless rollback); `UPDATE_HEALTH_WAIT_SECONDS` (30).

### 15.5 Provenance and stored metadata keys

- **Provenance keys** written into safetensors `__metadata__`, GGUF key-values and ONNX `metadata_props`: `rastai.run_id`, `rastai.recipe`, `rastai.derived_from`, `rastai.created_with`, `rastai.licenses`.
- **Tensor names** in a reward model's `adapter.safetensors`: `reward_head.weight`, `reward_head.bias`.
- **`croissant.json`**: the Croissant metadata `dataset.export` writes beside exported files; also detected on import.
- **`gateway_log.sampling_json` keys:** `template_source`, `engine_build`.

### 15.6 UI ids and keys

- **Section ids:** `home`, `inference`, `training`, `designer`, `gym`, `data`, `plugins`, `remote`, `settings`; plugin sections `psychology`, `eval`.
- **Panel ids:** `core.lineage`, `core.assistant` (Phase 2, plan §10 row 45), `psychology.live`, `psychology.steer`, `psychology.branches`, `eval.verify`, `eval.vote`.
- **Lens ids:** `psychology.entropy`, `psychology.logit_lens`, `psychology.attention`, `psychology.sae_features`, `psychology.moe_routing`, `psychology.depth_attention`, `psychology.latent_cache`.
- **SAE loader ids:** `psychology.gemma_scope`, `psychology.llama_scope`.
- **Settings page ids** (`settings_pages[]{page_id, title}`): `psychology.settings` (the `psychology.*` settings keys).
- **View actions** (UI only, never sent to the daemon): `view.section.open`, `view.panel.open`, `view.window.open`, `view.palette.repeat_last`. A second window opens at `/?new_window=1#<route>` when the webview has no new-window hook.
- **Context keys** for palette prefill and keybinding `when`: `section`, `focus` (`chat`, `canvas`, `timeline`, `document`, `table`, `palette`), `conversation_id`, `document_id`, `run_id`, `checkpoint_id`, `model_ref`, `session_id`.
- **Connection statuses:** `connecting`, `connected`, `reconnecting`, `resyncing`, `offline`, `signed_out`, `paused`.
- **localStorage keys:** `draft:<section>:<subject_id>` (unsent drafts), the palette's recent entries, the last route per section. localStorage is per origin, so a daemon on another port starts with no drafts.
- **URL fragment:** `#[/<section_id>/<segments>][?<query>]`, reserved key `login`; `#/open?path=<file>` from the desktop shell.

### 15.7 Kinds, ids and metric names

| Kind | Values |
|---|---|
| Artifact kinds (`artifacts.kind`) | `adapter`, `checkpoint_export`, `gguf`, `onnx`, `eject`, `design_import`, `compile_report`, `dataset_snapshot`, `dataset_report`, `eval_result`, `judge_transcript`, `judge_calibration`, `elo_fit`, `anchor_answers`, `rollout_trace`, `sae`, `replay`, `replay_summary`, `tensor_fetch`, `steering_vector`, `projection`, `probe`, `attribution_graph`, `routing_stats`, `model_diff`, `sae_fit_check`, `project_export` |
| Recipe ids | `classification`, `pretraining`, `sft`, `dpo`, `grpo` (setting `sequence_level_ratio`; GSPO is `true`), `reward_model`, `ppo`, `sae`, `jepa`, `synthetic_qa`; method `full`/`lora`/`qlora` is a setting; plugin recipe `psychology.steering_distill` |
| Gym recipe settings | `group_size` (8), `max_turns` (32), `infra_retry_limit` (1), `min_valid_group_members` (2), `max_dropped_groups_in_a_row` (3), `partial_group_rule` (`recompute`, `mark_partial`), `step_hold_timeout_seconds` (1800) |
| Metric ids (registry, namespaced) | `eval.exact_match`, `eval.keyword`, `eval.regex`, `eval.judge`, `eval.pairwise_judge`, `eval.pass_at_k`, `eval.perplexity`, `eval.bits_per_byte`, `eval.drift`, `eval.reward_model_score`, `eval.choice_loglikelihood`, `psychology.model_diff` |
| Training metric names (`run.metrics`) | `train.loss`, `train.learning_rate`, `train.grad_norm`, `train.tokens_per_second`, `train.samples_seen`, `train.vram_peak_bytes`, `validation.loss`, `validation.pairwise_accuracy`; recipe metrics as `<recipe>.<name>` |
| Self-test metric names (`run.metrics` of a `doctor_selftest` run, `step` = the GPU's physical index; M2-20) | `self_test.matmul_relative_error.<dtype>.<size>` (`self_test.matmul_relative_error.bfloat16.4096`), `self_test.forward_relative_error`, `self_test.gpu_seconds` (the GPU's measured time, 4.4) |
| Gym metric names | `logprob_mismatch_mean`, `zero_variance_group_fraction`, `pass_at_1`, `pass_at_k`, `peek_overhead_percent` |
| `GetSecret` purposes | `hf_download`, `hf_upload`, `adapter:<name>`, `mysql:<connection_name>` |
| Egress purposes (`EgressActive.purpose`, 7.3) | `api_adapter`, `hf_download`, `hf_cdn_download`, `hf_api` (M2-18), `hf_upload`, `remote_node`, `archive` |
| `GatewayGenerateRequest.purpose` | `rollout`, `judge`, `command`, `replay` |
| Data-import modes | dataset (default), `run_logs` (log import) |

### 15.8 Paths, files and fixtures

| Name | What |
|---|---|
| `[workspace.metadata.rastai.allowlist]` in `Cargo.toml` | the §27 crate table as data, read by `check-deps` |
| `deps/engines/uv.json` | pinned uv version and hashes; the pinned uv ships next to the `rastai` binary and is pushed to paired nodes. Keys: `format_version` (1), `about`, `version`, `release_url` (the release folder the archives come from), `targets` (by Rust target triple: `archive`, `archive_sha256` (the release tooling checks the download), `binary` (the file inside), `binary_sha256` (the node checks the binary it runs, M2-16)) |
| `.rastai-ready` | the ready marker of `<data>/envs/<environment_id>-<lock_hash12>/` (8.1), JSON written last through a temporary file, synced, renamed and the folder synced: `format_version` (1), `lock_hash` (`blake3:<64 hex>`), `python_version`, `torch_version`, `backend` (from the check line, 15.2). A marker that can't be read or holds another lock hash counts as none (M2-16) |
| `hardware_profile.json` | `<data>/node/hardware_profile.json` (8.1, 4.4; M2-20), written by the node only, through `hardware_profile.json.tmp` (created new, mode 0600, synced, renamed, folder synced): `format_version` (1), `hardware` (the `HardwareProfile` as detected at node start, with `self_test_unix_ms` and `self_tests`, protobuf JSON), `self_test` (`job_id`, `run_id`, `environment_id`, `environment_lock_hash` (empty for a named environment folder), `gpu_indices`, `fingerprint` (the started record's `HardwareFingerprint`, protobuf JSON)). Read at node start, at most `HARDWARE_PROFILE_MAX_BYTES` |
| `manifest.json` (in a `system.bundle` zip) | `format_version` (1), `created_unix_ms`, `app_version`, `about`, `entries` (`name`, `source`, `size_bytes`, `cut`, `lines_dropped`), `skipped` (`source`, `reason`) (6.7; M2-20) |
| `python/envs/environments.json` | per environment: selection rule, supported AMD gfx targets, expected download size (`expected_download_gib`), the lock (`lock`, null while pending) and the PyTorch build (`pytorch_build`); with `format_version` and `about` (layout python.md 11.1) |
| `python/conftest.py`, `tests/conftest.py` | shared pytest fixtures. `python/conftest.py`: `repo_root`, `fixtures_folder` (`fixtures/`); skips `gpu` tests without a device and `posix_only` tests on Windows; `import_workspace_packages` imports each `python/<name>/<name>/` package before collection, so pytest's importlib mode never stands a namespace package in for it. `tests/conftest.py` (M2-08): `repo_root`, `fixtures_folder` and `random_weight_folder` (a session factory: a config file and a seed give a model folder with seeded random weights written by our writer, once per session); it imports `tests/parity/hf_reference.py` first, which sets the offline variables, and sets `FLOAT32_MATMUL_PRECISION` (`highest`) and `CPU_THREADS` (1: the tiny models ran about 100 times slower threaded on a busy machine, and one thread is what makes the two sides' bit identity reproducible: with 4, Llama 3.2's bf16 eager logits differ from the reference's at one position by 3.9e-3) |
| `tests/pyproject.toml` | the settings of the repository-level Python tests run from `tests/` (M2-08): ruff extends `python/pyproject.toml`; pytest collects `parity/` with `parity/` on the import path. `tests/crash/` and `tests/e2e/three_surfaces/` keep their own, so they never load `tests/conftest.py` |
| `fixtures/parity/tokenizer.json`, `fixtures/parity/tokenizer_config.json`, `fixtures/parity/chat_template.jinja`, `fixtures/parity/README.md` | the parity harness's tiny tokenizer (M2-08): one token per character, Gemma's special tokens at Gemma's ids, 91 ids that fit the tiny configs' vocabulary of 96, written by `tools/fixtures/make_parity_tokenizer.py`; Gemma 3's chat template, written by hand (the README says from where and what is and isn't checked) |
| `cache_folder` files (node-local) | `anchors/<base_model_hash12>-<anchor_set_hash12>-<template_hash12>.safetensors`, `drift/<model_hash12>-<prompt_set_hash12>.safetensors`, `tokenized/<dataset_hash12>-<template_hash12>.safetensors`, `images/<dataset_hash12>-<side>.safetensors` |
| `tools/codegen/rewrite_python_imports`, `tools/fixtures/render_chat_templates.py`, `tools/fixtures/make_textcnn_tiny.py`, `tools/fixtures/make_safetensors_corpus.py`, `tools/fixtures/make_parity_tokenizer.py` (M2-08), `tools/bench/gateway-load/`, `tools/bench/tokenizer/` | dev tooling, never shipped. `rewrite_python_imports` is buf's Python plugin: it runs grpcio-tools' generators and rewrites `rastai.` imports to `rastai_proto.` (node layout 3.4) |
| `tools/fixtures/pyproject.toml`, `tools/fixtures/tests/` | the fixture generators' ruff and pytest settings (ruff extends `python/pyproject.toml`); `test_make_textcnn_tiny.py` checks that `make_textcnn_tiny.py` writes the committed `fixtures/datasets/textcnn_tiny.*` bytes, and `test_make_safetensors_corpus.py` that `make_safetensors_corpus.py` writes the committed `fixtures/safetensors/` files, and `test_make_parity_tokenizer.py` that `make_parity_tokenizer.py` writes the committed `fixtures/parity/` tokenizer (M2-08) |
| `tools/codegen/pyproject.toml`, `tools/codegen/tests/` | the Python codegen tools' ruff and pytest settings (ruff extends `python/pyproject.toml`); `test_rewrite_python_imports.py` |
| `crates/rastai-proto/src/generated/`, `python/rastai_proto/rastai_proto/`, `packages/proto/src/generated/`, `packages/proto/src/index.js` | the three folders `buf generate` writes from `buf.gen.yaml` and `check-generated` compares; `@rastai/proto`'s hand-written entry, one re-export line per `.proto` file |
| `catalog/errors/RRS-<letter>.json`, `catalog/terms/terms.json`, `plugins/<name>/catalog/errors.json`, `plugins/<name>/catalog/terms.json` | the catalog sources (10): each file is a JSON array of entries; a source that doesn't exist yet holds none |
| `catalog/README.md` | how to add a code, the command area of each "not available yet" code, and the withdrawn draft numbers (10.2) |
| `crates/rastai-diag/src/generated/` (`mod.rs`, `catalog_table.rs`, `terms_table.rs`), `packages/catalog/src/generated/catalog.js`, `python/rastai_plugin/rastai_plugin/catalog/generated.py`, `docs/reference/errors.md` | the four outputs `rastai-catalog-codegen` writes and `check-generated` compares (a folder it owns whole, or a single file); `packages/catalog/src/index.js` and `python/rastai_plugin/rastai_plugin/catalog/__init__.py` are hand-written |
| `schemas/<type>/<version>.json`, `schemas/commands/rastai.command.<command_id>/1.json`, `schemas/index.json`, `packages/formats/src/generated/`, `packages/client/src/generated/commands.js`, `python/rastai_formats/rastai_formats/generated/`, `docs/reference/commands.md` | the outputs `rastai-formats-codegen` writes and `check-generated` compares (`schemas/` as one folder until `schemas/names.json` joins it). A schema's `$id` is `https://schemas.rastai.dev/` plus its path under `schemas/`; a command schema holds `$defs` `arguments` and `result` beside the types they refer to. `index.json` holds `format_version` (1) and `schemas[]{schema_id, file, content_hash}` (the canonical-JSON BLAKE3 hash, as for documents, 5.1). `packages/formats/src/index.js`, `packages/formats/src/index.test.js`, `python/rastai_formats/rastai_formats/__init__.py` and `python/rastai_formats/tests/test_generated.py` are hand-written |
| `tools/codegen/tests/catalog_checks.rs`, `tools/codegen/tests/outputs_check.rs` | the catalog rules (codes well formed, unique, in the owner's file and range, never deleted since the merge base; `catalog_ranges.rs` equals the 10.1 table; the codes and severities equal 10.3; every `RRS-` code in first-party source outside its tests is in the catalog; call-site placeholders match their entries) and the outputs checks (generated catalog JavaScript passes `tsc` and the catalog's JavaScript and Python read back the entries; the formats type modules and command wrappers pass `tsc` against the JSON rastai-formats writes, run in Node, and the formats Python round-trips that JSON); the merge-base and outputs tests are `#[ignore]`d in a plain `cargo test` and run by `just codegen-check` |
| `fixtures/proto-golden/<package>/<MessageName>.json`, `.binpb`, `fixtures/proto-golden/README.md` | one filled golden per message: protobuf JSON with proto field names, and its binary form from `buf convert`; read by `crates/rastai-proto/tests/golden.rs`, `python/rastai_proto/tests/test_golden.py` and `packages/proto/src/golden.test.js` |
| `crates/rastai-proto/tests/services.rs`, `python/rastai_proto/tests/test_services.py` | the gRPC services build from the generated code: a tonic server stub per service (Rust), and per service its RPC list, a grpcio servicer on a server, and a `WorkerService` call over a Unix socket (Python) (node layout 3.5) |
| `fixtures/proto-golden/commands/without_stability/`, `fixtures/proto-golden/events/without_stability/` | a `CommandDescriptor` and an `EventTypeDescriptor` without `stability`, as a daemon that predates the field sends them; the three golden tests check that they decode as `STABILITY_UNSPECIFIED` (read as `PREVIEW`) and round-trip (node layout 3.5) |
| `fixtures/proto-golden/commands/connect_json/` (`cases.json` and its `.binpb` files) | the Connect JSON of the six `CommandService` messages as protobuf-es writes, accepts and refuses it: `encode` (a binary message and its exact text), `decode` (an accepted input and the text written back) and `refuse` (an input protobuf-es refuses, with the daemon's code and path); checked against protobuf-es by `packages/proto/src/golden.test.js` and against `rastai-server`'s codec by `crates/rastai-server/tests/connect_protocol.rs` (control-plane layout 11.3) |
| `tools/checks/check-deps`, `tools/checks/check-imports`, `tools/checks/check-generated`, `tools/checks/check-colors`, `tools/checks/check-no-typescript`, `tools/checks/check-fuzz-locks`, `tools/checks/check-unsafe`, `tools/checks/check-no-pickle`, `tools/checks/check-dco`, `tools/checks/check-names`, `tools/checks/check-schema-diff` | CI checks (the last two in M1, 12.6) |
| `tools/checks/repo_files.py`, `tools/checks/pyproject.toml`, `tools/checks/tests/` | the checks' shared helpers (tree walk, `--root`, the report format, the JavaScript and Rust string and comment splitters); their ruff and pytest settings (ruff extends `python/pyproject.toml`); one test file per check, each running it on passing and failing fixture trees, and `test_repo_files.py` for the shared splitters |
| `schemas/names.json`, `schemas/events/<event_type>.json` | generated by codegen, checked in (12.6) |
| `tools/github/sync_backlog.py` | syncs labels, milestones and issues from `backlog.json` (M1-07) |
| `tools/release/apparmor/rastai` | the AppArmor profile granting `userns` (8.8) |
| `.dev/envs/cpu` | (dev only, git-ignored) the developer's cpu environment, with the dev group (pytest, ruff, maturin): `just check` runs pytest and ruff from it and the tests that need a real worker run it; the node's own environments are its uv folders from M2-16 |
| `templates/tutorials/first-run.tutorial.json` (Phase 2) | the first tutorial (plan §10 row 45) |
| `fixtures/event-logs/good.log`, `torn_tail.log`, `corrupt_middle.log`, `sequence_gap.log`, `from_python.log`, `fixtures/event-logs/README.md` | the event-log reader fixtures (7.1, 12.5): four whole records; the fourth frame cut halfway (`Incomplete`); a flipped bit in the second frame's body (`Corrupt`, `RRS-S2002`); records 1, 2 and 4 (`RRS-S2003`). Built by the recipes in `crates/rastai-store/tests/event_log_fixtures.rs`, which fails if a file and its recipe differ; the Python writer's tests (`python/rastai_worker/tests/test_event_log.py`) write the same bytes and give the same verdicts. `from_python.log` is written by the Python writer (its recipe is in `test_event_log.py`, which fails if the file and the recipe differ): seven records of every durable event type a worker writes; `crates/rastai-store/tests/python_log_compat.rs` reads it frame for frame and checks that the Rust writer writes the same file |
| `fixtures/data-dirs/two_runs/data/`, `fixtures/data-dirs/README.md` | the offline rebuild's data folder (13.2 of the control-plane layout, flows/platform.md 6.4): two runs' `run.json` and `events.log`, the daemon log and one blob. Built by the recipe in `crates/rastai-store/tests/rebuild_index.rs`, which fails if a file and its recipe differ (M1-33) |
| `fixtures/hardware/<case>/` (`proc/`, `pci/`, `kfd/`, `tools/`, `expected.json`), `fixtures/hardware/README.md` | machines as hardware detection saw them (M1-42): `/proc` files, display devices and kfd nodes from sysfs (PCI addresses written with `-` for `:`, which Windows can't check out), and `nvidia-smi`'s answers; `expected.json` is the profile and note codes detection must give. Cases: the owner's RTX 5080 + RTX 3090 + gfx1036 box, each device alone, and no GPU. Read by `crates/rastai-node/tests/hardware.rs` and `handshake.rs`, which lay a case out as `/sys` and `/proc` |
| `fixtures/ops/<op>.json`, `fixtures/ops/README.md` | one golden per op with shapes (5.3, 12.5), from M1-18 the eight TextCNN ops and from M2-01 the six decoder ops (`attention`, `feed_forward`, `residual_add`, `rms_norm`, `layer_norm`, `unembed`): each case's attributes, input shapes, output shapes, parameter count and FLOPs, with the FLOP convention stated in the file; `crates/rastai-formats/tests/op_shapes.rs` checks the shapes, the Python compiler (M1-35) and live stats (M6-E02) all three numbers (the six decoder ops' Python match landed with M2-03, and `python/rastai_models/tests/test_op_fixtures.py` runs every golden case) |
| `fixtures/models/textcnn/expected_counts.json`, `fixtures/models/README.md` | the TextCNN template's parameter counts (M1-35): `design` (the template's path), `parameter_count` (3,290,692), `trainable_parameter_count` and `node_parameter_counts` (each graph node's count); `python/rastai_models/tests/test_compile.py` checks the compiled template against it, and Rust live stats (`modelspec_stats.rs`, M6-E02) will too (12.5) |
| `templates/designs/textcnn.rrsmodel` | the TextCNN template (M1-18): the owner's 5-layer TextCNN (embedding 25,000 × 128, five `conv1d` of 64 filters with kernels 3, 4, 5, 4, 3, ReLU, global max pooling, dropout 0.5, 4 classes; 3,290,692 parameters), ported off torchtext and `.pt`; it reads with no diagnostic and is written in the stable form (`tests/documents_corpus.rs`) |
| `fixtures/documents/any/invalid/` | document corpus cases every type shares (syntax, import limits, the shared header, an unknown `type`); their `type` names no real type, so the verdicts hold as types are added (`fixtures/documents/README.md`) |
| `fixtures/datasets/textcnn_tiny.jsonl`, `fixtures/datasets/textcnn_tiny.csv` | synthetic 4-label dataset written by us (2,000 rows), and its first 200 rows as CSV; both are the seeds of `rastai_data`'s reader mutation test (`fixtures/datasets/README.md`) |
| `fixtures/jobs/textcnn_train/job.json` | a launch file for the worker's train job test |
| `packages/ui/src/tokens/light.theme.json`, `packages/ui/src/tokens/dark.theme.json`, `packages/ui/src/tokens/high_contrast.theme.json` | the built-in themes as `rastai.theme/1` files, each setting every color role (frontend layout 2.10; high contrast is DESIGN-03, base `dark`); `tokens/built-in-themes.js` imports them, and `crates/rastai-formats/tests/theme_tokens.rs` reads the same files through `read_document` |
| `packages/ui/src/fonts/Geist[wght].woff2`, `packages/ui/src/fonts/Geist-Italic[wght].woff2`, `packages/ui/src/fonts/GeistMono[wght].woff2`, `packages/ui/src/fonts/OFL.txt`, `packages/ui/src/fonts/README.md` | the bundled Geist and Geist Mono faces (DESIGN-03, ui-design.md 4.5): variable woff2 files copied from github.com/vercel/geist-font release v1.7.2, the SIL OFL 1.1 text beside them, and the source release and file checksums; `styles/base.css` loads them with `@font-face` from this folder (local files only) |
| `fixtures/ui/fragments.json` | the URL fragments the web app is opened with (frontend layout 2.6): `cases[]` of `fragment`, `search` (the real query string, never read for a code), `login_code` and `fragment_after_removal` (null when there is no code, or nothing to remove); read by `@rastai/client`'s `login.test.js`, and by `apps/web`'s `route.test.js`, which adds each case's route |
| `<config>/auth/secrets.enc`, `<config>/auth/secrets.key`, `secrets.enc.tmp`, `secrets.key.tmp` | the encrypted secret store and its key (8.1, 8.5): ChaCha20-Poly1305 through ring in `rastai-server/src/secrets_file.rs`, both mode 0600 and written through their `.tmp` file like `owner.token`; a mode other than 0600 is refused (`RRS-S4005`) |
| `fixtures/hf-server/` | a local fake of the HF endpoints the download client uses |
| `fixtures/mcp/e2e/` | the three-surfaces golden MCP transcripts (M1-49): `three_surfaces.jsonl` (a token with `read` and `training`) and `chat_only_token.jsonl`, with the format and placeholders in its `README.md` |
| `docs/architecture/contracts-changes/<task_id>.md` | the change entries of this file after v1.2 item 10, one file per task id (for example `M1-25.md`), each holding that task's entries in the order its PRs added them; a PR adds its own task's file and never edits another task's |
| `docs/adr/0033-unsafe-statvfs.md` | ADR-0033: `unsafe` for one `statvfs` call in `crates/rastai-store/src/disk_space.rs` |
| `docs/adr/0034-login-codes-loopback-host-owner-token.md` | ADR-0034: login codes and origin-bound sessions, the loopback Host rule, the `owner.token` refusal, the reattach order |
| `docs/adr/0035-mysql-long-term-archive.md` | ADR-0035: the optional long-term archive in the owner's MySQL or MariaDB; supersedes ADR-0003 decision 6 in part and amends ADR-0002 decision 7 |
| `docs/adr/0036-frontend-plain-javascript.md` | ADR-0036: plain JavaScript + React, JSDoc checked by checkJs; supersedes ADR-0023's TypeScript section and ADR-0019 decision 5 ("a renderer is a TS class") in part |
| `docs/adr/0037-borrowed-decoders-and-parser-fuzzing.md` | ADR-0037: `miniz_oxide` and torchvision decoders, one implementation per parser, the fuzz rule; supersedes ADR-0029 decision 1 in part |
| `docs/security/threat-model.md` | assets, trust boundaries, attackers, mitigations and the test for each (M1-56), including the row for themes and plugin UIs that hide or disguise security UI |

### 15.9 CI, recipes, tests and environment variables

| Name | Kind | Meaning |
|---|---|---|
| `.github/workflows/ci.yml` | CI | manual runs only (`workflow_dispatch`) while the repository is private (PROC-01); pull requests and pushes to main when CI returns: jobs `checks` (runs `just check`, including `check-names` and `check-schema-diff` against the PR's base branch), `dco`, `test-rust-linux`, `test-rust-macos`, `test-rust-windows`, `test-python`, `test-python-macos`, `test-python-windows`, `test-crash` (M1-48), `test-js`, `test-js-macos`, `e2e-surfaces` (M1-49), `parity-cpu` (M2-08: runs `just parity`) |
| `.github/workflows/nightly.yml` | CI | manual runs only (`workflow_dispatch`) while the repository is private (PROC-01), schedule when CI returns; main only: fuzz targets (10 minutes each), `node-over-ssh` (the local suites against `rastai node serve` in an sshd container; nightly only, never a required PR job, owner 2026-10-11) |
| `.github/workflows/nightly-gpu.yml` | CI | schedule and manual triggers on main only, on the self-hosted runner (labels `gpu-nvidia`; `gpu-amd` from M10), run as a separate OS user `rastai-runner`; secret `HF_READ_TOKEN` (read-only) for gated real-weight parity once the repo is public |
| `.github/workflows/release.yml` | CI | packaging and signing |
| `tools/ci/install-dev-tools` | CI | installs the pinned dev tools a CI job names: `just`, `uv`, `node` (with pnpm through corepack), `cargo-deny` and `buf` into `~/.local/bin`, each download checked against its SHA-256; `browsers` (Linux only): the headless Chromium and WebKit builds of the pinned `playwright`, checked against their SHA-256 and unpacked where Playwright looks for them (`~/.cache/ms-playwright`, or `PLAYWRIGHT_BROWSERS_PATH`), plus WebKit's two extra Ubuntu libraries from `apt-get download` into WebKit's own folder when the system lacks them; `protoc-gen-prost` and `protoc-gen-tonic` with `cargo install --locked` into `~/.cargo/bin`, skipped when the one on PATH already has the pinned version (the `checks` job restores them from its cache). The versions match the justfile, `package.json` and `python/pyproject.toml` (`tests/workspace/ci-workflows.test.js`) |
| `tools/hooks/pre-push` | git hook | runs `just check` before every push and refuses the push if it fails; refuses without running it when the working tree has uncommitted changes or untracked files (`.gitignore` respected) or a pushed ref is not the checked-out commit; a push of only deletions skips it; POSIX sh; skipped only with `git push --no-verify` (plan 3.6). `just install-hooks` turns it on |
| `mysql-archive` (M11-E07) | CI job | the archive and the MySQL reader against MySQL 8.4 and 9.7, MariaDB and MinIO |
| `just check`, `check-names`, `check-schema-diff`, `build`, `test-rust`, `fmt-check`, `lint`, `deny`, `test-python`, `test-python-portable`, `test-js`, `check-js`, `env-cpu`, `env-js`, `env-locks`, `parity`, `test-gpu`, `e2e-surfaces`, `e2e-web`, `dev-web`, `serve-dev`, `test-archive`, `test-crash`, `test-daemon-jobs`, `test-templates`, `loop-cpu`, `codegen`, `codegen-check [base]`, `proto-check`, `wasm`, `wheel`, `check-deps`, `check-unsafe`, `check-no-pickle`, `check-imports`, `check-colors`, `check-no-typescript`, `check-fuzz-locks`, `check-dco [range]`, `install-hooks`, `web-embed`, `release-linux`, `fuzz <crate> <target> [seconds]` | `just` recipes | `check` is the gate every PR passes (format, lint, tests, codegen and repo checks, `check-names` and `check-schema-diff` included; 12.6); `check-js` runs `tsc --noEmit` over `jsconfig.json`; `env-cpu` syncs `.dev/envs/cpu` from the cpu lock with `uv sync --frozen`; `env-js` installs the JS dev tools from `pnpm-lock.yaml`; `test-python-portable` runs the pure-compute packages with `-m 'not posix_only'`; `test-crash` runs the kill -9 matrix (`tests/crash/`): it builds the debug `rastai` binary the rows run as their daemon, then `rastai-crash-tests`' `#[ignore]`d rows one at a time, then the worker's kill -9 tests there with pytest, in the cpu environment; `check` runs it while CI is manual-only (M1-48); `parity` runs `tests/parity/` from `tests/` (pytest in the cpu environment, offline): the parity suite against transformers on the tiny random-weight configs, CPU only, and `check` runs it while CI is manual-only (M2-08); `test-daemon-jobs` runs `rastai-server`'s `#[ignore]`d `tests/train_jobs.rs`, the real TextCNN train job through the daemon and its embedded node, in the cpu environment (M1-47); `test-templates` checks the `rastai plugin new` templates; `loop-cpu` runs `tests/loop/` (the full CPU loop under 10 minutes); `codegen` regenerates every generated folder (`buf generate`, then `rastai-catalog-codegen`) and `codegen-check` fails if that changes anything (it runs `tools/checks/check-generated`), then runs `rastai-codegen`'s `#[ignore]`d tests: the catalog's merge-base check against `base` and the outputs check; `check-deps`, `check-unsafe`, `check-no-pickle`, `check-imports`, `check-colors`, `check-no-typescript` and `check-fuzz-locks` each run the `tools/checks` script of the same name, all in `check` (`check-fuzz-locks` resolves every `crates/*/fuzz/` workspace with `cargo metadata --locked`, 12.5); `check-dco` checks the sign-offs of a commit range (default `origin/main..HEAD`) for the `dco` CI job; `install-hooks` sets `core.hooksPath` to `tools/hooks` in the clone's own git config (never `--global`), so git runs `tools/hooks/pre-push`; `proto-check` runs buf lint and `buf breaking`; two private helper recipes (`[private]`, hidden from `just --list`, never called directly) serve the proto recipes: `require-version` is the one exact-version check of a tool, and `proto-tools` runs it for buf and the Rust protoc plugins before `codegen` and `codegen-check`; `wasm` builds `rastai-diag` for `wasm32-unknown-unknown` (M1, in `check`) and, from M4, the `rastai-formats` WASM binding; `wheel` builds the `rastai-formats` Python binding; `web-embed` builds `apps/web` for embedding in the binary; `release-linux` builds the AppImage and `.deb` |
| `gpu`, `posix_only`, `fuzz` | pytest markers | GPU-only; needs Unix sockets, flock or `setsid` (skipped on Windows); seeded mutation tests |
| `tests/e2e/three_surfaces/` | test | M1-49: the same commands over Connect JSON on HTTP, the `rastai` verbs and `rastai mcp` against one `rastai serve --headless` give the same outcomes and diagnostics (pytest in the cpu environment, `just e2e-surfaces`); the UI joins with the web shell; grows each milestone |
| `tests/e2e/reconnect.spec.js`, `tests/e2e/training-view.spec.js`, `tests/e2e/psychology-latency.spec.js` | tests | resync and Regenerate after a daemon kill; M4-E12; the M4 p95 < 50 ms round trip |
| `tests/crash/chat_daemon_kill` | test | daemon killed mid-stream (8.3) |
| `tests/crash/tests/kill_matrix.rs` | test | the kill -9 rows of flows/platform.md 6.5 for the skeleton, one module each in `tests/crash/tests/kill_matrix/`: `daemon_kill_embedded_node.rs` (row 1, the §32 exit), `daemon_kill_before_commit.rs` (row 2), `daemon_kill_worker_finishes.rs` (row 3), `daemon_kill_mid_command.rs` (row 9), `worker_kill_mid_frame.rs` (row 11), `worker_kill_normal_run.rs` (row 13), with `scenario.rs`, `daemon_process.rs`, `processes.rs`, `commands.rs` and `checks.rs` (the checks after every row) (M1-48) |
| `tests/crash/test_worker_kill9.py`, `tests/crash/test_worker_survives_node_restart.py`, `tests/crash/worker_support.py`, `tests/crash/conftest.py`, `tests/crash/pyproject.toml` | tests | the worker's kill -9 tests: mid-append and mid-checkpoint with the next job of the run, and a node killed under a training worker that registers again; their shared helpers and settings (M1-48) |
| `crates/rastai-server/tests/journal_redaction.rs` | test | a marker string in every `content` field appears nowhere in `rastai.db` or the archive's `command_journal` (5.1, 6.5) |
| `tests/parity/hf_reference.py` (`OFFLINE_ENVIRONMENT`, `ATTENTION_EAGER`, `ATTENTION_SDPA`, `ATTENTION_IMPLEMENTATIONS`, `LOADING_PROBLEM_KEYS`, `RenderedChat`, `reference_version`, `reference_offline_mode`, `load_config_from_hub`, `load_reference_config`, `reference_class_name`, `reference_tensor_shapes`, `load_reference_model`, `reference_logits`, `load_reference_tokenizer`, `begin_text_id`, `encode_text`, `render_chat`), `tests/parity/parity_prompts.py` (`ParityPrompt`, `scored_positions`, `build_parity_prompts`, `long_prompt_length`, `check_prompt_fits`, `plain_prompt`, `chat_prompt`, `long_prompt`, `TINY_TOKENIZER_FOLDER`, `SPEC_FILE`, `SHORT_PROMPT_NAME`, `CHAT_PROMPT_NAME`, `CODE_PROMPT_NAME`, `LONG_PROMPT_NAME`, `SHORT_PROMPT`, `CHAT_MESSAGES`, `CODE_PROMPT`, `LONG_PROMPT_TOKEN_COUNT`, `WINDOW_CROSSINGS`, `VOCABULARY_SIZE_KEY`, `CONTEXT_LENGTH_KEY`, `SLIDING_WINDOW_KEY`), `tests/parity/template_forced.py` (`find_template_forced_positions`, `message_spans`, `sentinel_messages`, `template_pieces`, `placed_message_end`, `token_is_from_a_message`, `SENTINEL_FORMAT`), `tests/parity/parity_criteria.py` (`LogitComparison`, `compare_logits`, `fp32_parity_problems`, `bit_identity_problems`, `bf16_drift_problems`, `drift_ratio`, `decode_problems`, `FP32_MAX_ABS_LOGIT_DIFF_LIMIT`, `FP32_MEAN_KL_LIMIT`, `FP32_TOP1_AGREEMENT_REQUIRED`, `BF16_DRIFT_RATIO_LIMIT`, `BF16_TOP1_MARGIN`, `DECODE_MAX_ABS_LOGIT_DIFF_LIMIT`, `DECODED_TOKEN_COUNT`), `tests/parity/parity_models.py` (`write_random_weight_folder`, `write_perturbed_folder`, `read_weights`, `read_config`, `load_rastai_model`, `rastai_logits`, `rastai_decoded_logits`, `decoded_positions`, `DEFAULT_WEIGHT_SEED`, `RASTAI_KERNELS`), `tests/parity/test_parity_harness.py`, `tests/parity/test_parity_prompts.py`, `tests/parity/test_template_forced.py`, `tests/parity/test_gemma3_parity.py`, `tests/parity/test_llama_parity.py` | tests | the parity harness (M2-08; layout python.md 12): `hf_reference.py` is the only test-time `transformers` import (2.5; offline, safetensors only, no remote code, a load with a missing, unused or misshapen weight refused); a family takes part with its `config.json` alone (the tensor names and shapes come from transformers' class for it, the weights from a seed through our writer), and the harness's own tests run on every tiny config of `fixtures/models/` (Gemma 3, Llama 2, Llama 3.2); the prompts are the spike's short, chat, code and long, the long one crossing the config's sliding window three times; positions whose next token the chat template wrote are skipped (each message placed against a second render with sentinels in place of the contents, so a message is never found inside the template's own text); every problem names the prompt, the position and the max abs logit difference. The two family files (M2-09) run on Gemma 3 and both Llama configs: on tiny random weights the gate is bit identity (`torch.equal`) with the reference at matching kernels (eager with eager, sdpa with sdpa), in fp32 and bf16, on every prompt, on one CPU thread; beside it, one test per spec §17 clause, none able to fail on equal logits: fp32 max |Δlogit| and top-1 for each of Rastai's kernels (eager, sdpa, math) against each of the reference's, bf16 drift with both sides at the same kernel, cache decode against each full pass, and the chat prompt's template-forced positions skipped; Rastai's math kernel, which has no reference counterpart, is held in bf16 to Rastai's own bf16 eager logits by drift ratio alone; measured with torch 2.14.1+cpu and transformers 5.17.0 (the cpu lock) |
| `tests/gpu/test_real_weight_parity.py`, `tests/gpu/test_live_panel_overhead.py`, `tests/gpu/test_dpo_anchor_drift.py`, `tests/gpu/test_gym_peek_overhead.py` | GPU tests | M2-10; the +35% live-panel budget (nightly, fails above it); DPO anchors before L2; peek overhead |
| `rastai-bot` | GitHub machine account | pushes agent branches and opens their PRs |
| `lane-a/<id>-<slug>`, `lane-b/<id>-<slug>` | branch names | the two work lanes |
| Labels and milestone titles | GitHub | the exact strings in plan 8.2–8.3 and `backlog.json`; milestones M1–M11 |
| `RASTAI_HOME`, `RASTAI_<SECTION>__<KEY>` | environment | data-directory override; settings layer |
| `PYO3_BUILD_EXTENSION_MODULE` | environment (dev and CI; set to `1` for every cargo command by `.cargo/config.toml`) | pyo3's own switch (0.29) that builds `rastai-formats-python` as an extension module, without linking libpython; maturin sets it too |
| `RASTAI_BASE_REF` | environment (dev and CI) | the branch a change merges into (default `origin/main`); the justfile's `base_branch` reads it, so `proto-check`, the catalog's merge-base check (`just codegen-check`) and `check-schema-diff` compare against its merge base; CI's `checks` job sets it to the pull request's base |
| `RASTAI_JOB_TOKEN`, `RASTAI_RUN_ID`, `RASTAI_PLUGIN_DATA_DIR`, `RASTAI_PLUGIN_DATA_READ_ONLY` (L2), `RASTAI_PROVIDER_SOCKET`, `RASTAI_SOURCE_SECRET` | environment (set by the node or daemon) | job token; run id for logs; plugin data folder; downgrade guard; provider socket; a `data_import` job's MySQL source credential from `GetSecret`, read once at start and removed from the environment (8.7) |
| `RASTAI_DAEMON_SOCKET`, `RASTAI_URL`, `RASTAI_TOKEN` | environment (set by the user) | how the SDK and the MCP bridge find and authenticate to a daemon |
| `RASTAI_TEST_PAUSE_AT`, `RASTAI_TEST_HF_HUB`, `RASTAI_TEST_UV_BUNDLE`, `RASTAI_TEST_NODE`, `RASTAI_TEST_SSH`, `RASTAI_TEST_MYSQL_URL`, `RASTAI_TEST_MARIADB_URL`, `RASTAI_TEST_S3_URL` | environment (tests only) | pause at a named point for the kill -9 matrix (the process that reaches the point stops itself with SIGSTOP, once; only debug builds of the daemon and the node honour it, and the node passes it on to its workers; the points: `daemon.run_tail.before_commit`, `daemon.run_tail.after_metrics_commit`, `daemon.journal.started`, `daemon.bundle.partial_written` (M2-20: `system.bundle` after its `.partial` file is synced, before the link), `node.run_events.after_metrics_sent`, `worker.event_log.after_metrics_frame`, `worker.event_log.mid_metrics_frame`; M1-48; `node.self_test.after_verdicts_applied`, between a self-test's applied verdicts and its final job state, M2-20); a loopback port a debug `rastai serve` sends every Hugging Face Hub request to, the kill -9 download row's fake Hub (M2-19); a folder whose `envs/` and `uv-bin/uv` a debug `rastai serve`'s embedded node uses as its bundle and uv instead of the ones beside the executable, the uv's hash taken from that file, the kill -9 environment-install row's stand-ins (M2-19 part B); `ssh` pairs the test daemon with the sshd-container node; enables the real-SSH test; the addresses of the `mysql-archive` job's MySQL, MariaDB and MinIO services (M11-E07; the archive tests skip when unset) |
| `RASTAI_TEST_NODE_FOLDER` | environment (tests only) | `crates/rastai-node/tests/reattach.rs` starts its own test binary again with this set to a test folder, which runs only a node in that folder, so the kill -9 tests can SIGKILL a node process mid-run (M1-45); `tests/download_job.rs` does the same for a node mid-download, and to start a node with `HF_HUB_OFFLINE` in its environment (M2-17); `tests/environments.rs` does the same for a node killed mid-sync (kill -9 row 5) and to start a node with `HSA_OVERRIDE_GFX_VERSION` in its environment (M2-16) |
| `RASTAI_TEST_WORKER_THREADS` | environment (tests only) | the CPU thread count of every worker a test daemon's node starts, passed on as `OMP_NUM_THREADS` (torch's CPU threads); only debug builds of the node pass it on, and nothing else from the test environment reaches a worker; `just test-crash` and `just test-daemon-jobs` set it to 2 so that several training workers don't oversubscribe the machine (issue #263) |
| `store.rebuild.after_run_folders`, `store.rebuild.before_swap`, `store.rebuild.before_rename` | `RASTAI_TEST_PAUSE_AT` points (tests only; `rastai storage rebuild-index` reads the variable in debug builds only) | where the rebuild stops itself with SIGSTOP, so `crates/rastai-cli/tests/rebuild_index.rs` SIGKILLs it there and finds the old index whole (M1-33) |

### 15.10 Constants other docs depend on

Each lives at the top of the file that owns it, with a comment saying why.

| Constant | Value | Owner |
|---|---|---|
| `STOP_GRACE_SECONDS` | 120 | `rastai-node` |
| `EVICTION_GRACE_SECONDS` | 10 | `rastai-node` |
| `WORKER_REGISTER_TIMEOUT_SECONDS` | 60 | `rastai-node` |
| `HOST_RECONNECT_TIMEOUT_SECONDS` | 300 | `rastai_worker`, `rastai-node` (`jobs/reattach.rs`: the node waits as long) |
| `TAIL_POLL_MS` | 50 | `rastai-node` |
| `LIVE_QUEUE_CAPACITY` | 4096 | `rastai-node` |
| `RAM_RESERVE_BYTES` | 4 GiB | `rastai-node` |
| `FAST_RUNTIME_SLOTS`, `FAST_QUEUE_LIMIT` | 1, 16 | `rastai-node` |
| `HF_LOCK_WAIT_SECONDS` | 600 | `rastai-node` |
| `HF_TOKEN_RENEW_MARGIN_SECONDS` | 60 | `rastai-node` (`jobs/download_job.rs`): a `download` job asks `GetSecret` again when the token it holds expires within this time (4.4) |
| `HF_TOKEN_RETRY_SECONDS` | 30 | `rastai-node` (`jobs/download_job.rs`): after a `GetSecret` call that got no answer, the job asks again no sooner than this (4.4) |
| `HF_LOCK_POLL_SECONDS`, `DOWNLOAD_RETRY_FIRST_SECONDS`, `DOWNLOAD_RETRY_MAX_SECONDS` | 1, 1, 60 | `rastai-node` (`downloads.rs`) |
| `HF_HUB_HOST`, `HF_HUB_PORT`, `HF_HUB_OFFLINE_VARIABLE`, `HF_DOWNLOAD_EGRESS_PURPOSE`, `HF_CDN_EGRESS_PURPOSE` | huggingface.co, 443, `HF_HUB_OFFLINE`, `hf_download`, `hf_cdn_download` | `rastai-node` (`downloads.rs`); the CDN purpose tags the request to the host an LFS file's redirect names (M2-17) |
| `DETECTION_TOOL_TIMEOUT_SECONDS` | 5 | `rastai-node` |
| `SELF_TEST_START_TIMEOUT_SECONDS`, `SELF_TEST_GPU_TIMEOUT_SECONDS` | 120 (a launch's spawn to its first `hardware.gpu_self_test_begun`, and a verdict to the next GPU's begun record), 60 (a GPU's `hardware.gpu_self_test_begun` to its verdict) (M2; the watchdog of 4.4) | `rastai-node` |
| `JOB_WAIT_POLL_SECONDS` | 2 (M2; how often `rastai doctor` reads `job.get` while its job is `queued`, 6.7) | `rastai-cli` |
| `SELF_TEST_BUDGET_SECONDS` | 20 | `rastai_worker` |
| `MATRIX_SIZES`, `TOLERANCE_BY_DTYPE` | (64, 1024, 4096); `float32` 1e-4, `bfloat16` 2e-2, `float16` 2e-3 (relative error against float64 on the CPU; platform flow 1.6, 4.4) (M2) | `rastai_worker` |
| `UNSUPPORTED_DTYPE_ERRORS` | `not implemented for 'BFloat16'`, `not implemented for 'Half'`, `CUBLAS_STATUS_NOT_SUPPORTED`, `HIPBLAS_STATUS_NOT_SUPPORTED` (the only warm-up errors that leave a dtype out, 4.4) (M2) | `rastai_worker` |
| `SELF_TEST_SEED`, `SELF_TEST_PROMPT_TOKEN_IDS` | 20; the ids 2 to 17 in order (16 tokens) (M2) | `rastai_worker` |
| `HARDWARE_PROFILE_MAX_BYTES` | 1 MiB (M2; the node's read and the bundle's entry cap share it) | `rastai-core` (`paths.rs`) |
| `BUNDLE_MAX_BYTES`, `BUNDLE_LOG_TAIL_BYTES`, `BUNDLE_ROTATED_LOGS`, `BUNDLE_FAILED_JOBS`, `BUNDLE_STDERR_TAIL_BYTES` | 32 MiB, 4 MiB, 2, 10, 64 KiB (6.7) (M2) | `rastai-server` |
| `PLUGIN_MODULE_RESTART_DELAYS_SECONDS` | 1, 5, 30 (a fourth crash in 5 minutes disables the plugin) | `rastai-node` |
| `DOWNLOAD_RETRY_LIMIT` | 10 tries, 1 s doubling to 60 s | `rastai-node` |
| `HF_API_EGRESS_PURPOSE` | `hf_api`: the daemon's own Hub API calls (`hf.login`, `hf.license.check`) | `rastai-node` (`hf_account.rs`) |
| `GET_SECRET_LIFETIME_SECONDS` | 900: how long a node keeps a value from `GetSecret` before it asks again | `rastai-server` (`nodes/node_hub.rs`) |
| `NODE_UPDATE_HEALTH_SECONDS`, `NODE_UPDATE_MAX_STARTS` | 60, 3 (L2) | `rastai-node` |
| `PLUGIN_COMMAND_TIMEOUT_SECONDS` | 30 | `rastai-server` |
| `LOGIN_CODE_LIFETIME_SECONDS` | 60 | `rastai-server` |
| `SESSION_IDLE_EXPIRY_HOURS` | 24 | `rastai-server` |
| `IDEMPOTENCY_KEY_LIFETIME_HOURS` | 24 | `rastai-server` |
| `UNDO_STEPS_PER_DOCUMENT` | 1000 | `rastai-server` |
| `INDEX_BATCH_RECORDS`, `INDEX_BATCH_MS` | 256, 100 | `rastai-server` |
| `INDEX_DISK_FULL_RETRY_SECONDS` | 10 | `rastai-server` |
| `NODE_RECONNECT_BACKOFF_SECONDS` | 1 doubling to 30 | `rastai-server` |
| `UPDATE_HEALTH_WAIT_SECONDS` | 30 | `rastai-server`, `rastai-cli` |
| `DB_SNAPSHOT_MAX_AGE_HOURS` | 24 (L2) | `rastai-server` |
| `CRASH_REPORTS_KEPT`, `CRASH_REPORT_STDERR_TAIL_LINES` | 10, 50 | `rastai-server` |
| `CRASH_REPORT_MIN_INTERVAL_MINUTES` | 60 (L2: the per-kind rate limit) | `rastai-server` |
| `CRASH_REPORT_ISSUE_URL` | the project's GitHub new-issue page | `rastai-server` |
| `BLOB_GC_GRACE_HOURS`, `STALE_TEMP_AGE_HOURS`, `QUOTA_WARNING_FRACTION` | 24, 1, 0.9 | `rastai-store` |
| `SALVAGE_WINDOW_ROWS` | 256 (L2) | `rastai-store` |
| `DAEMON_LOCK_WAIT_SECONDS` | 10 | `rastai-cli` |
| `EVENT_LOG_RESERVE_BYTES` | 1 MiB | `rastai_worker` |
| `METRICS_FSYNC_INTERVAL_SECONDS` | 1 | `rastai_worker`, `rastai-store` (`event_log/writer.rs`, `SyncPolicy::Batched`) |
| `DECODE_SLOT_COUNT` | 2 | `rastai_models` |
| `ARCHIVE_BACKOFF_MIN_SECONDS`, `ARCHIVE_BACKOFF_MAX_SECONDS`, `ARCHIVE_LAG_WARNING_HOURS` | 5, 300, 24 (defaults of the `archive` settings) | `rastai-archive` |

### 15.11 Names rejected or replaced

| Proposed name | Where | Replaced by, or why rejected |
|---|---|---|
| `system.login_code.create`, `rastai ui`, `rastai login-code` | frontend, designer-gym-remote drafts | `token.login_code.create`, `rastai open [--print-url]`, the generated verb `rastai token login-code create` |
| `X-Rastai-Plugin` header | platform draft | `ExecuteRequest.acting_plugin_id` |
| `SELF_TEST_JOB_TIMEOUT_SECONDS` (60 from spawn) | platform flow 1.6, contracts 15.10 before M2-20 | `SELF_TEST_START_TIMEOUT_SECONDS` and `SELF_TEST_GPU_TIMEOUT_SECONDS`: a timeout for the whole job blamed the GPU in progress for a slow start and left the GPUs after a hung one untested (4.4) |
| `position{x, y}` on graph nodes | frontend | `layout{x, y, collapsed}` |
| `WorkerHostService.Tokenize`, `gateway.tokenize` | training-evaluation, inference v1 | `WorkerHostService.TokenizeChat` |
| `WorkerHostService.StartJob`, `host.start_job` | Python, frontend, contracts v1 | `CommandReply.follow_up_jobs` |
| `chat.lens.set`, `chat.interventions.set` | inference v1 | `chat.settings.set` with `lens` and `interventions` |
| `prepare_turn`, `run_turn` | inference v1 | `prepare_chat`, `run_chat` |
| `InterventionBuffers`, `MAX_DECODE_SLOTS`, `RECLAIM_GRACE_SECONDS`, `LEASE_RECLAIM_WAIT_SECONDS`, `CANCEL_GRACE_SECONDS` | inference, platform drafts | `InterventionHook`, `DECODE_SLOT_COUNT`, `EVICTION_GRACE_SECONDS`, `STOP_GRACE_SECONDS` |
| `TOKEN_PARITY_CHECK_STRINGS`, `SERVE_WATCH_INTERVAL_SECONDS`, `LLAMA_SERVER_*` (inference) | inference | the node layout's parity probe and `fast_runtime.rs` constants |
| `check_data_policy` in the gateway's `privacy.rs`; `crates/rastai-server/src/handlers/chat.rs`; `context.gateway` | inference v1.1 | `check_data_policy` in `rastai-server/src/policy.rs`; `commands/handlers/chat.rs`; `context.server.gateway` |
| `gateway.request_logged` carrying the full record | node layout v1 | the content-free `GatewayRequestLogged` plus a record blob (4.9) |
| `RegisteredCommand`, `JobRequest`, `CommandError` | contracts v1, control-plane drafts | the generated `CommandDescriptor` with `CommandRow`; the generated `JobSpec`; `Vec<Diagnostic>` |
| `GatewayLogRecord` | contracts v1 | `GatewayLogEntry` (proto, 4.9) |
| `run_job(job, host, events)` with three arguments and `EventLogWriter` | contracts v1 | `run_job(job, host, events, control)` with `JobEvents`, `JobControl` |
| `SamplerPlugin` | Python layout | `Sampler` |
| `plan_placement` (Python), `tests/parity/test_placement_parity.py` | Python, designer-gym-remote | `plan_layer_placement` in Rust only; Python has `apply_placement` (2.4 rule 10) |
| Python strict safetensors header checks in `rastai_models/io/safetensors_reader.py` ("deliberate twin") | Python layout | `rastai_formats.check_safetensors_header` (2.4 rule 10) |
| `rastai.client.connect()` | frontend | `rastai.connect()` returning `DaemonClient` |
| `votes.jsonl` in `<data>/plugin-data/eval/` | contracts v1, training-evaluation | `evals/votes.rrsdata`, a project document (decision 9) |
| `fast_runtime_vllm.rs`, `VllmLaunch`, `VllmProcess`, `VLLM_MAX_SEQUENCES`, `VLLM_STARTUP_TIMEOUT_SECONDS`, environment `vllm-cuda13`, `python/envs/vllm-cuda13/`, capability flag `generate.fast.vllm`, `<state>/logs/vllm/<job_id>.log`, `RRS-G3011`, `ModelInfo.engine_build` value `vllm <version>` | node layout | out of the prototype (decision 8); an external vLLM is an `OpenAiAdapter` endpoint with `proxy` replays |
| `settings` table in `rastai.db` | spec v5.3 §19, platform §8.4 | the files of 11.1 only |
| `STOP` sent as SIGTERM; exit codes "0–4"; "kinds with nothing to save exit 0 on SIGTERM" | platform drafts | the `JobSignal` table (4.4) and exit codes 0, 1, 2, 3, 4, 75 (9.1) |
| `design_import` job kind | designer-gym-remote | job kind `compile` (`design_import` stays an artifact kind) |
| `rastai-env-ok.json`; `<data>/node/known_hosts` | designer-gym-remote | `.rastai-ready`; `<data>/node/ssh_known_hosts` |
| `pass_at_k` as a bare registry name | contracts v1 | `eval.pass_at_k` |
| In-house DEFLATE (~400 lines) and in-house PNG/JPEG decoders | control-plane, Python | `miniz_oxide` behind `zip/inflate.rs`; `torchvision.io.decode_image` behind `image_decode.py` (decision 5) |
| `tracing` (Rust), pydantic | spec v5.3 §25, §20 | the in-house JSON-lines logger; dataclasses |
| REST + SSE/WebSocket for the UI | spec v5.3 §16 | Connect (protobuf over HTTP) |
| TypeScript source: `.ts`/`.tsx` files, `tsconfig.json`, `tsconfig.base.json` (strict), "TS packages", "TS plugin SDK", `test-ts`, `test-ts-macos`, `just test-ts`, `*.spec.ts`, `*.test.ts`, `macro-recorder.ts` and every other `.ts` name in the frontend layout | frontend, plan | `.js`/`.jsx`, `jsconfig.json`, `jsconfig.base.json` (checkJs), "JS packages", "JS plugin SDK", `test-js`, `test-js-macos`, `just test-js`, `*.spec.js`, `*.test.js` (ADR-0036) |
| `vizColors` as the canvas's color source | frontend | `canvasColors(tokens)` for the graph renderer; `vizColors` stays for charts |
| `rastai.theme/1` with only `name`, `colors`, `spacing_px`, `font_sizes_px`, `radius_px` | frontend | the full row in 5.2 and 5.6 |
| A managed sandbox network allowlist only in Phase 2 (node §12 Q3) | node layout | the in-house egress proxy at §31 step 7 (M7-E02) |
| `rotate` a too-open `owner.token` | control-plane `auth_files.rs` draft | refuse to start, `RRS-C1008` |
| `type{}` as the theme token group key, and "type" as the token group's name anywhere | contracts v1.1 draft §5.2, plan M1-01a | `typography{}` everywhere (owner, 2026-10-11), because it collided with the shared header's `type` (5.2, 5.6); the `--rr-font-*` and `--rr-line-height-*` variables don't change |
| `data_policy` in `project.json`; `projects.data_policy` in `rastai.db` | contracts v1.1 draft, platform 10.1 | `privacy.data_policy` in the project's `settings.json` only (11.1) |
| `apps/desktop/src-tauri` as the crate's name | contracts v1.1 §2.1, 15.1 | the Cargo package `rastai-desktop` (the binary's name), so `check-names` can match it |
| `RRS-D3001` for every MySQL source failure; `RRS-D1003` for a non-PNG/JPEG image | training-evaluation, Python drafts | `RRS-D3005`–`D3009`; `RRS-D1001` (format), `RRS-D1002` (more than 1% failed), `RRS-D1004` (too large); `RRS-D1003` stays "Python converter raised" |
| `InterventionHook` in `rastai_models` | contracts v1.1 draft | `rastai_lens/interventions.py` |
| `gateway.port`, `RASTAI_GATEWAY__PORT` (the settings-precedence example) | contracts 11.1, plan and backlog M1-21, control-plane layout | `daemon.port`, `RASTAI_DAEMON__PORT`: the 11.2 `gateway` section has no `port`, so `gateway.port` was never a key |

---

## 16. Plan §10 Conflicts: The Answers in v1.1

Every row of plan §10 (1–45) has one answer: rows 1–37 in the first table, rows 38–45 in the second. "Default" means the owner accepted the row's default on 2026-10-10. The fixes in the docs that lost go in the same M1-01 wave as one-line pointers.

| Row | Answer | Where in this file |
|---|---|---|
| 1 | `token.login_code.create` | 6.4 |
| 2 | Default: `rastai open [--print-url] [--replace-older-daemon]`; `DesktopLaunchInfo`; the shell never reads `owner.token` and makes no HTTP request; file paths reach the web app as `#/open?path=`; `rastai tunnel` mints the box's code with `rastai token login-code create` over SSH (ADR-0034 restates ADR-0006 decision 4) | 3.1, 3.2, 4.7 |
| 3 | `ExecuteRequest.acting_plugin_id` only; no header | 4.2 |
| 4 | Exit codes 0, 1, 2, 3, 4, 75; 4 is `EXIT_EVENT_LOG_UNWRITABLE` → job `failed`, `RRS-S3002` | 9.1 |
| 5 | `Register` first, token-hash check, then `Hello` (ADR-0034 restates ADR-0001 decision 5) | 3.2, 9.1 |
| 6 | Only `job_token_hash` on disk; the token travels in `RASTAI_JOB_TOKEN` | 3.2, 8.4 |
| 7 | The owning crate's values and names: `EVICTION_GRACE_SECONDS` 10, `STOP_GRACE_SECONDS` 120 | 15.10 |
| 8 | Collisions resolved here; the owning layout's numbers kept where they didn't collide | 10.2, 10.3 |
| 9 | `WorkerHostService.TokenizeChat` with a render-only mode | 4.5 |
| 10 | `layout{x, y, collapsed}` | 5.2 |
| 11 | `weights` is a list of `{source, family, name_mapping, prefix}` | 5.2 |
| 12 | `.rastai-ready`; `<data>/node/ssh_known_hosts` | 8.1 |
| 13 | `design.import` runs as job kind `compile` | 9.1 |
| 14 | Plain HTTP over local sockets in M1-41; HTTPS in M2-14 (no new names) | 3.2 |
| 15 | One function, `rastai_store::free_bytes` (`statvfs`), used by the store and the node; ADR-0033 accepted, so `df` is not used | 2.5 |
| 16 | `zip/reader.rs` in M2-22 and `jobs/doctor_selftest.py` in M2-20 (plan only) | none |
| 17 | Namespaced registry ids: `eval.pass_at_k` | 2.4 rule 6, 15.7 |
| 18 | One writer of a run log: the job, or the chain driver for chain runs | 7.1 |
| 19 | `run_job(job, host, events, control)` | 12.3 |
| 20 | `LogSink::log_request` returns `LogCommit` | 12.2 |
| 21 | All crate dependency edits adopted; new crates `rastai-formats-wasm`, `rastai-formats-python`, `rastai-codegen`, `rastai-crash-tests` (and `rastai-archive`, decision 17) | 2.1 |
| 22 | Any loopback Host on any port; Origin equals `http://` plus Host; plus origin-bound sessions and the `Sec-Fetch-Site` rule (decision N4) | 3.2 |
| 23 | The assistant row and its `gateway_log` row in one transaction after generation; a daemon kill keeps the user row only | 8.3 |
| 24 | The `JobSignal` table; every kind exits 75 on SIGTERM | 4.4 |
| 25 | Only pinned requests reclaim evictable leases; `may_reclaim_evictable` is an `optional bool` (unset = true) | 4.1, 9.4 |
| 26 | llama-server's key saved in the `serve_fast` job's `job.json` (0600); a restarted node re-adopts a live server | 3.1, 8.4 |
| 27 | The in-house HTTP CONNECT egress proxy on a per-run network, at §31 step 7 (M7-E02) | 3.1, 15.1 |
| 28 | `prepare_chat`, then `chat.send` commits the user row, then `run_chat`; `generate_chat` for `/v1` | 15.1 |
| 29 | Recapture only when the set of hooked points changes; value changes are buffer writes in `InterventionHook`; two graph variants per slot, `off` and `summary` | 15.2 |
| 30 | `psychology.intervention.set` resolves and validates, then calls `chat.settings.set` (`lens`, `interventions`); sliders call `chat.settings.set` directly | 6.4, 2.4 rule 12 |
| 31 | `follow_up_jobs`; no `WorkerHostService.StartJob` in the prototype | 4.5 |
| 32 | The server plans layer placement and writes `placement{}`; Python only applies it (strengthened: no Python planner at all) | 2.4 rule 10 |
| 33 | The node gateway returns the record in `GenerateFinished.gateway_log`; the job appends `gateway.request_logged` (content-free payload plus record blob); the daemon writes `gateway_log` with `run_id` and `finish_reason` | 4.9, 7.3, 8.3 |
| 34 | `WorkerHostService.ListTools` and `CallTool` through the node's `rastai-mcp` client | 4.5 |
| 35 | ADR-0020: 0 passed, 1 failed, 2 errored, cancelled or refused | 6.4 |
| 36 | Refuse to start with `RRS-C1008`; never rotate | 3.2 |
| 37 | One `RRS-C1009`, raised by `check_data_policy` | 10.1 |

**Other contradictions settled in v1.1 and v1.2.** Rows 38–45 are plan §10's own numbers; row 45 is a v1.2 default, open to the owner. The last two rows have no plan §10 row; they were settled while folding in names.

| # | Topic | Disagreement | Answer |
|---|---|---|---|
| 38 | Blind A/B votes | a project document (Python layout §9.2) vs `votes.jsonl` plugin data (contracts v1 §8.1, training-evaluation §7.1, §10.3) | `evals/votes.rrsdata`, inline preference rows with `source = blind_vote` and `chosen_side`; `eval.vote` is undoable and journaled; Elo reads it like any preference dataset (decision 9) |
| 39 | Managed vLLM | the node layout §7.8 builds one; plan §12 Q13 defers it | out of the prototype; every vLLM name in 15.11 is withdrawn (decision 8) |
| 40 | Settings table | platform §8.4 lists a `settings` table in `rastai.db` | no settings table; files only (decision 2, 8.2) |
| 41 | Catalog numbers | the collisions of 10.2 | 10.2 |
| 42 | When the Rust safetensors header check lands | control-plane §4.13 (step 2) vs Python §2.9 (the wheel's `check_safetensors_header` must exist in M1) | M1: M1-34 ports the header check into `rastai-formats` and exposes it through the wheel; M2-13 keeps the `ByteSource` reader, the writer's planner and `model_hash` (2.4 rule 10) |
| 43 | Sessions across a daemon restart | frontend §19 Q5 assumed they survive; platform 4.1 drops them | sessions live in daemon memory; a restart signs everyone out (`RRS-U0003`); the desktop shell reruns `rastai open --print-url` |
| 44 | `node-over-ssh` | a required PR job in `ci.yml` (plan v1.2 8.7) vs a nightly job | `nightly.yml`, on schedule and `main` only (15.9); the PR-level `ssh-loopback` and `remote-network-drop` jobs stay required |
| 45 | Tutorials and assistant skills | the frontend layout builds them from step 2 and step 8, the control-plane layout writes `tutorial.rs` at step 1. ADR-0017 decision 3, spec §31's Phase 2 list ("guided tutorials ... the L3 work") and the plan's level table make them Phase 2, and no backlog task builds them. Spec §4 and §7 on their own say only that tutorials are polished in Phase 2, which would leave room for a basic tutorial in the prototype | Default, for the owner to accept or override: Phase 2, following ADR-0017. `tutorial.list`, `tutorial.check` (6.4), `rastai.tutorial/1` (5.2), the `assistant_skills` key and `assistant.skill@1` (5.2, 5.5, unsupported until then), `core.assistant` (15.6), `assistant-skills.js` (15.3) and `templates/tutorials/` (§1, 15.8) are marked "(Phase 2)"; the layouts keep the design and point to plan §10 row 45 |
| none | Branch picks | `.rrsdata` `examples[]` references vs inline rows (training-evaluation §15 asked for a plan row) | Prefer this branch writes inline rows with copied token IDs; `examples[]` references are only for `dataset.from_conversations` (5.2) |
| none | Psychology analyses | contracts v1 put the math in `rastai_psychology` | the math is in `rastai_lens`; the plugin owns commands, jobs and UI (section 1) |
