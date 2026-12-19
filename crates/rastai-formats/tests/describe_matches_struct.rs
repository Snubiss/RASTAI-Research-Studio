//! Every description lists exactly the fields its struct's serde writes, with matching kinds (layout 4.11). A
//! description that drifts from its struct would let layer 2 pass a file that serde then refuses, or refuse a file
//! serde would read; this test catches both in CI.
//!
//! Each type is checked with a filled value: every optional field set, so serde writes every key. A document type's
//! PR adds one test here with its own filled value, for the document and for every part of it; the core commands'
//! argument and result types have one test per area (M1-22).

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fmt::Debug;

use rastai_formats::commands::COMMAND_TYPES;
use rastai_formats::commands::command::{CommandListArgs, CommandListResult};
use rastai_formats::commands::job::{
    JobCancelArgs, JobCancelResult, JobGetArgs, JobGetResult, JobListArgs, JobListResult, JobSummary,
};
use rastai_formats::commands::model::{
    GpuFit, ModelDownloadArgs, ModelDownloadFile, ModelDownloadResult, ModelInspectArgs, ModelInspectResult,
    ModelListArgs, ModelListResult, ModelSummary,
};
use rastai_formats::commands::node::{NodeListArgs, NodeListResult, NodeStatusArgs, NodeStatusResult, NodeSummary};
use rastai_formats::commands::plugin::{PluginListArgs, PluginListResult, PluginSummary};
use rastai_formats::commands::secret::{
    SecretDeleteArgs, SecretDeleteResult, SecretListArgs, SecretListResult, SecretSetArgs, SecretSetResult,
    SecretSummary,
};
use rastai_formats::commands::settings::{
    SettingKeySource, SettingsGetArgs, SettingsGetResult, SettingsSetArgs, SettingsSetResult,
};
use rastai_formats::commands::system::{
    FirstRunStep, SystemEnvInstallArgs, SystemEnvInstallResult, SystemEnvListArgs, SystemEnvListResult,
    SystemFirstRunStatusArgs, SystemFirstRunStatusResult, SystemHardwareArgs, SystemHardwareResult, SystemShutdownArgs,
    SystemShutdownResult, SystemStatusArgs, SystemStatusResult,
};
use rastai_formats::commands::token::{
    TokenCreateArgs, TokenCreateResult, TokenListArgs, TokenListResult, TokenLoginCodeCreateArgs,
    TokenLoginCodeCreateResult, TokenRevokeArgs, TokenRevokeResult, TokenSummary,
};
use rastai_formats::commands::train::{TrainJobArgs, TrainStartArgs, TrainStartResult, TrainingPlan};
use rastai_formats::describe::registry::{describe_all_types, find_description};
use rastai_formats::describe::structure_check::{StructureCheck, find_mismatches};
use rastai_formats::documents::lock::{LockEnvironment, LockFile, LockedModel, LockedPlugin};
use rastai_formats::documents::model::{
    GraphEdge, GraphNode, InputRange, InputSpan, ModelDefaults, ModelDtype, ModelGraph, ModelSpec, Objective,
    ObjectiveKind, OutputHead, TrainMode, WeightsSource,
};
use rastai_formats::documents::model_ops::{
    ActivationAttributes, ActivationFunction, AttentionAttributes, AttentionVariant, ClassifierHeadAttributes,
    ConcatAttributes, Conv1dAttributes, DropoutAttributes, EmbeddingAttributes, FeedForwardAttributes,
    FeedForwardVariant, LayerNormAttributes, LinearAttributes, PoolAttributes, PoolMode, ResidualAddAttributes,
    RmsNormAttributes, RopeScaling, RopeSettings, UnembedAttributes,
};
use rastai_formats::documents::plans::{EnvironmentInstallPlan, ModelDownloadPlan, ModelDownloadPlanFile};
use rastai_formats::documents::plugin_manifest::{
    CommandContribution, EventHandlerContribution, PanelContribution, PanelPlacement, PluginCommandKind,
    PluginContributions, PluginEngines, PluginManifest, PluginProvider, PluginPython, PluginUi, PluginUiKind,
    SectionContribution, SettingsPageContribution, ThemeContribution,
};
use rastai_formats::documents::project::Project;
use rastai_formats::documents::resume::{ResumeDataloader, ResumeState};
use rastai_formats::documents::run_record::{
    RunBaseModel, RunChain, RunChainStep, RunKind, RunRecipe, RunRecord, RunSource,
};
use rastai_formats::documents::settings::{
    DataPolicySetting, DensitySetting, LogLevelSetting, RuntimeSetting, SettingsCheckpoint, SettingsCompute,
    SettingsDaemon, SettingsDocument, SettingsEval, SettingsGateway, SettingsGpuAssignment, SettingsHf,
    SettingsInference, SettingsLogging, SettingsLora, SettingsNodes, SettingsPlugins, SettingsPrivacy,
    SettingsPsychology, SettingsSampling, SettingsSandbox, SettingsSandboxCaps, SettingsStorage, SettingsTraining,
    SettingsUi, SettingsUpdates, UiModeSetting,
};
use rastai_formats::documents::theme::{
    COLOR_ROLES, ThemeBase, ThemeColors, ThemeDensity, ThemeDocument, ThemeElevation, ThemeFocusRing, ThemeFontSizes,
    ThemeFontWeights, ThemeLineHeights, ThemeMotion, ThemeRadius, ThemeSpacing, ThemeTypography,
};
use rastai_formats::documents::{DOCUMENT_TYPES, DocumentType};
use rastai_formats::header::{SHARED_HEADER_TYPE_NAME, SharedHeader};
use rastai_formats::json::pointer::join_pointer;
use rastai_formats::json::positions::position_of;
use rastai_formats::json::pretty::pretty_json;
use rastai_formats::json::reader::read_json;
use rastai_formats::limits::ImportLimits;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const HASH: &str = "blake3:0000000000000000000000000000000000000000000000000000000000000000";

/// The checks every type gets: same keys, every value of its described kind, the written order is the description
/// order, and the written value reads back into an equal struct.
fn assert_description_matches<T: Serialize + DeserializeOwned + PartialEq + Debug>(filled: &T, type_name: &str) {
    let all_types = describe_all_types();
    let description = find_description(&all_types, type_name).unwrap();
    let written = serde_json::to_value(filled).unwrap();

    let mut written_keys: Vec<&str> = written.as_object().unwrap().keys().map(String::as_str).collect();
    let mut described_keys: Vec<&str> = description.fields.iter().map(|field| field.name.as_str()).collect();
    written_keys.sort_unstable();
    described_keys.sort_unstable();
    assert_eq!(
        written_keys, described_keys,
        "{type_name}: serde keys and described fields differ"
    );

    let check = StructureCheck {
        all_types: &all_types,
        report_unknown_fields: true,
    };
    assert_eq!(
        find_mismatches(&written, description, &check),
        vec![],
        "{type_name}: kinds differ"
    );

    assert_written_in_description_order(filled, type_name);
    let read_back: T = serde_json::from_value(written).unwrap();
    assert_eq!(&read_back, filled);
}

/// Files list fields in the struct's order (json/pretty.rs) and the codegen in the description's; they must agree,
/// so each described field must start on a later line of the written file than the one before it.
fn assert_written_in_description_order<T: Serialize>(filled: &T, type_name: &str) {
    let all_types = describe_all_types();
    let description = find_description(&all_types, type_name).unwrap();
    let text = pretty_json(filled).unwrap();
    let positions = read_json(&text, &ImportLimits::default()).unwrap().positions;
    let lines: Vec<u32> = description
        .fields
        .iter()
        .map(|field| position_of(&positions, &join_pointer("", &field.name)))
        .map(|position| position.unwrap().line)
        .collect();
    let mut sorted_lines = lines.clone();
    sorted_lines.sort_unstable();
    assert_eq!(
        lines, sorted_lines,
        "{type_name}: written order differs from description order"
    );
}

fn filled_header() -> SharedHeader {
    header_of_type("rastai.model")
}

/// A header with every field set, for a document of this type.
fn header_of_type(type_name: &str) -> SharedHeader {
    let mut requires = BTreeMap::new();
    requires.insert("psychology".to_string(), "^1.2".to_string());
    SharedHeader {
        schema_url: format!("https://schemas.example/{type_name}/1.json"),
        document_type: type_name.to_string(),
        schema_version: 1,
        created_with: "rastai 0.1.0".to_string(),
        id: "model_01J".to_string(),
        content_hash: HASH.to_string(),
        derived_from: vec![format!("model_00A@blake3:{}", "1".repeat(64))],
        authors: vec!["Ada".to_string()],
        license: "Apache-2.0".to_string(),
        source_url: "https://example.org/model".to_string(),
        requires,
    }
}

#[test]
fn the_shared_header_matches_its_description() {
    assert_description_matches(&filled_header(), SHARED_HEADER_TYPE_NAME);
}

#[test]
fn a_header_with_only_required_fields_still_writes_every_key() {
    let minimal: SharedHeader = serde_json::from_value(serde_json::json!({
        "$schema": "s", "type": "rastai.model", "schema_version": 1, "id": "model_1"
    }))
    .unwrap();
    let written = serde_json::to_value(&minimal).unwrap();
    let all_types = describe_all_types();
    let description = find_description(&all_types, SHARED_HEADER_TYPE_NAME).unwrap();
    for field in &description.fields {
        assert!(written.get(&field.name).is_some(), "{} is not written", field.name);
    }
    assert_eq!(written["license"], Value::String(String::new()));
}

// A command that takes nothing (`system.status`) has arguments with no fields, and so does residual_add, which takes
// no attributes: its empty type makes an attribute on it an unknown field. Every other type has some.
const OP_TYPES_WITH_NO_FIELDS: &[&str] = &["ResidualAddAttributes"];

#[test]
fn every_registered_description_has_fields() {
    for description in describe_all_types() {
        let may_be_empty =
            is_command_arguments(&description.name) || OP_TYPES_WITH_NO_FIELDS.contains(&description.name.as_str());
        assert!(
            may_be_empty || !description.fields.is_empty(),
            "{} has no fields",
            description.name
        );
        assert!(!description.doc.is_empty(), "{} has no doc", description.name);
    }
}

fn text(value: &str) -> String {
    value.to_string()
}

fn map_of(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries.iter().map(|(key, value)| (text(key), text(value))).collect()
}

fn json_map(value: Value) -> BTreeMap<String, Value> {
    serde_json::from_value(value).unwrap()
}

// Run record.

fn filled_chain_step() -> RunChainStep {
    RunChainStep {
        step_name: text("train"),
        child_run_id: text("run_01JA2B3C4D5E6F7G8H9J0K1M2R"),
        command_id: text("train.start"),
        arguments_json: text("{}"),
        optional: true,
    }
}

fn filled_run_record() -> RunRecord {
    RunRecord {
        header: header_of_type("rastai.run_record"),
        run_id: text("run_01JA2B3C4D5E6F7G8H9J0K1M2N"),
        kind: RunKind::Teach,
        job_spec: Some(json!({"job_id": "job_1"})),
        recipe: Some(RunRecipe {
            name: text("sft"),
            settings: json_map(json!({"epochs": 3})),
        }),
        dataset_hashes: vec![text(HASH)],
        base_model: Some(RunBaseModel {
            model_ref: text("hf:google/gemma-3-1b-it@main"),
            model_hash: text(HASH),
        }),
        plugin_versions: map_of(&[("eval", "1.0.0")]),
        environment_lock_hash: text(HASH),
        seed: Some(7),
        hardware_fingerprint: Some(json!({"gpu_names": []})),
        git_commit: text("0123abc"),
        app_version: text("0.1.0"),
        parent_run_id: text("run_01JA2B3C4D5E6F7G8H9J0K1M2P"),
        chain: Some(RunChain {
            steps: vec![filled_chain_step()],
        }),
        source: Some(RunSource {
            kind: text("tensorboard"),
            location: text("/runs/old"),
            original_run_id: text("old-1"),
        }),
        created_at: text("2026-10-11T12:00:00Z"),
    }
}

#[test]
fn the_run_record_and_its_parts_match_their_descriptions() {
    let run_record = filled_run_record();
    assert_description_matches(&run_record, "RunRecord");
    assert_description_matches(run_record.recipe.as_ref().unwrap(), "RunRecipe");
    assert_description_matches(run_record.base_model.as_ref().unwrap(), "RunBaseModel");
    assert_description_matches(run_record.chain.as_ref().unwrap(), "RunChain");
    assert_description_matches(&filled_chain_step(), "RunChainStep");
    assert_description_matches(run_record.source.as_ref().unwrap(), "RunSource");
}

// Resume state.

fn filled_resume_state() -> ResumeState {
    ResumeState {
        header: header_of_type("rastai.resume"),
        run_id: text("run_01JA2B3C4D5E6F7G8H9J0K1M2N"),
        step: 1500,
        epoch: 1,
        samples_seen: 48000,
        dataloader: ResumeDataloader {
            dataset_hash: text(HASH),
            split: text("train"),
            shuffle_seed: 1234,
            epoch: 1,
            position: 16000,
        },
        rng_file: text("rng.safetensors"),
        weights_file: text("adapter.safetensors"),
        optimizer_file: text("optimizer.safetensors"),
        scheduler: json_map(json!({"last_step": 1500})),
        recipe_state: json_map(json!({"anchor_index": 3})),
        created_at: text("2026-10-11T13:00:00Z"),
    }
}

#[test]
fn the_resume_state_and_its_part_match_their_descriptions() {
    let resume = filled_resume_state();
    assert_description_matches(&resume, "ResumeState");
    assert_description_matches(&resume.dataloader, "ResumeDataloader");
}

// Settings: every section and every key set.

fn filled_settings() -> SettingsDocument {
    SettingsDocument {
        header: header_of_type("rastai.settings"),
        ui: Some(filled_ui()),
        daemon: Some(filled_daemon()),
        gateway: Some(filled_gateway()),
        inference: Some(filled_inference()),
        psychology: Some(filled_psychology()),
        training: Some(filled_training()),
        eval: Some(filled_eval()),
        compute: Some(filled_compute()),
        nodes: Some(filled_nodes()),
        storage: Some(filled_storage()),
        hf: Some(filled_hf()),
        plugins: Some(filled_plugins()),
        privacy: Some(filled_privacy()),
        sandbox: Some(filled_sandbox()),
        logging: Some(filled_logging()),
        updates: Some(filled_updates()),
    }
}

fn filled_ui() -> SettingsUi {
    SettingsUi {
        mode: Some(UiModeSetting::Basic),
        theme: Some(text("dark")),
        density: Some(DensitySetting::Compact),
        locale: Some(text("en")),
        reduced_motion: Some(true),
        colorblind_palette: Some(false),
    }
}

fn filled_daemon() -> SettingsDaemon {
    SettingsDaemon {
        port: Some(8899),
        listen: Some(text("127.0.0.1")),
        open_browser: Some(false),
        bus_buffer_events: Some(10000),
    }
}

fn filled_gateway() -> SettingsGateway {
    SettingsGateway {
        enabled: Some(true),
        retention_days: Some(30),
        incognito_default: Some(false),
        redact_pii_on_export: Some(true),
        default_adapter: Some(text("openai")),
    }
}

fn filled_psychology() -> SettingsPsychology {
    SettingsPsychology {
        live_panel: Some(true),
        overhead_budget_percent: Some(35.0),
        sae_layers_default: Some(vec![4, 8]),
        top_k: Some(16),
        summary_layer_top_k: Some(8),
        sae_fit_max_fvu_increase: Some(0.05),
    }
}

fn filled_eval() -> SettingsEval {
    SettingsEval {
        drift_prompt_set: Some(text("default")),
        run_on_new_checkpoint: Some(true),
        judge_default: Some(text("api:openai/judge")),
    }
}

fn filled_compute() -> SettingsCompute {
    SettingsCompute {
        default_node: Some(text("local")),
        gpu_assignment: Some(SettingsGpuAssignment {
            chat: Some(vec![0]),
            training: Some(vec![1, 2]),
        }),
        vram_reserve_bytes: Some(1 << 30),
        sandbox_cap: Some(8),
    }
}

fn filled_nodes() -> SettingsNodes {
    SettingsNodes {
        heartbeat_seconds: Some(5),
        missed_heartbeats_unreachable: Some(3),
        ssh_binary: Some(text("ssh")),
    }
}

fn filled_storage() -> SettingsStorage {
    SettingsStorage {
        data_dir: Some(text("/data/rastai")),
        quota_bytes: Some(1 << 40),
        gc_interval_hours: Some(24),
        free_space_margin_bytes: Some(5 << 30),
    }
}

fn filled_hf() -> SettingsHf {
    SettingsHf {
        cache_dir: Some(text("/data/hf")),
        offline: Some(false),
    }
}

fn filled_plugins() -> SettingsPlugins {
    SettingsPlugins {
        dev_paths: Some(vec![text("plugins/psychology")]),
        experimental_apis: Some(false),
    }
}

fn filled_privacy() -> SettingsPrivacy {
    SettingsPrivacy {
        data_policy: Some(DataPolicySetting::TrustedRemote),
        crash_reports: Some(false),
        show_egress_badge: Some(true),
    }
}

fn filled_sandbox() -> SettingsSandbox {
    SettingsSandbox {
        engine_socket: Some(text("/run/podman/podman.sock")),
        default_caps: Some(SettingsSandboxCaps {
            cpu: Some(2),
            ram_bytes: Some(4 << 30),
            time_seconds: Some(600),
            pids_limit: Some(512),
            disk_bytes: Some(10 << 30),
        }),
    }
}

fn filled_logging() -> SettingsLogging {
    SettingsLogging {
        level: Some(LogLevelSetting::Debug),
        max_file_bytes: Some(10 << 20),
        keep_files: Some(5),
    }
}

fn filled_updates() -> SettingsUpdates {
    SettingsUpdates {
        channel: Some(text("stable")),
        auto_check: Some(true),
    }
}

fn filled_inference() -> SettingsInference {
    SettingsInference {
        default_runtime: Some(RuntimeSetting::Fast),
        default_model: Some(text("hf:google/gemma-3-1b-it@main")),
        small_model: Some(text("hf:google/gemma-3-270m-it@main")),
        sampling: Some(SettingsSampling {
            temperature: Some(0.7),
            top_k: Some(64),
            top_p: Some(0.95),
            repetition_penalty: Some(1.1),
            max_tokens: Some(1024),
            seed: Some(7),
        }),
        pin_attention_kernel_for_replay: Some(true),
    }
}

fn filled_training() -> SettingsTraining {
    SettingsTraining {
        anchors_default: Some(true),
        answer_only_loss: Some(true),
        gradient_checkpointing: Some(true),
        lora: Some(SettingsLora {
            rank: Some(16),
            alpha: Some(32),
        }),
        checkpoint: Some(SettingsCheckpoint {
            keep_last: Some(3),
            interval_minutes: Some(15),
            preemption_budget_seconds: Some(25),
        }),
        memory_cap_bytes: Some(20 << 30),
        auto_resume: Some(true),
        rlhf_reward_model_min_accuracy: Some(0.65),
    }
}

#[test]
fn the_settings_document_and_every_section_match_their_descriptions() {
    let settings = filled_settings();
    assert_description_matches(&settings, "SettingsDocument");
    assert_description_matches(settings.ui.as_ref().unwrap(), "SettingsUi");
    assert_description_matches(settings.daemon.as_ref().unwrap(), "SettingsDaemon");
    assert_description_matches(settings.gateway.as_ref().unwrap(), "SettingsGateway");
    let inference = settings.inference.as_ref().unwrap();
    assert_description_matches(inference, "SettingsInference");
    assert_description_matches(inference.sampling.as_ref().unwrap(), "SettingsSampling");
    assert_description_matches(settings.psychology.as_ref().unwrap(), "SettingsPsychology");
    let training = settings.training.as_ref().unwrap();
    assert_description_matches(training, "SettingsTraining");
    assert_description_matches(training.lora.as_ref().unwrap(), "SettingsLora");
    assert_description_matches(training.checkpoint.as_ref().unwrap(), "SettingsCheckpoint");
    assert_description_matches(settings.eval.as_ref().unwrap(), "SettingsEval");
    let compute = settings.compute.as_ref().unwrap();
    assert_description_matches(compute, "SettingsCompute");
    assert_description_matches(compute.gpu_assignment.as_ref().unwrap(), "SettingsGpuAssignment");
    assert_description_matches(settings.nodes.as_ref().unwrap(), "SettingsNodes");
    assert_description_matches(settings.storage.as_ref().unwrap(), "SettingsStorage");
    assert_description_matches(settings.hf.as_ref().unwrap(), "SettingsHf");
    assert_description_matches(settings.plugins.as_ref().unwrap(), "SettingsPlugins");
    assert_description_matches(settings.privacy.as_ref().unwrap(), "SettingsPrivacy");
    let sandbox = settings.sandbox.as_ref().unwrap();
    assert_description_matches(sandbox, "SettingsSandbox");
    assert_description_matches(sandbox.default_caps.as_ref().unwrap(), "SettingsSandboxCaps");
    assert_description_matches(settings.logging.as_ref().unwrap(), "SettingsLogging");
    assert_description_matches(settings.updates.as_ref().unwrap(), "SettingsUpdates");
}

#[test]
fn ui_theme_and_density_are_settings_keys() {
    let all_types = describe_all_types();
    let ui = find_description(&all_types, "SettingsUi").unwrap();
    let keys: Vec<&str> = ui.fields.iter().map(|field| field.name.as_str()).collect();
    assert!(keys.contains(&"theme") && keys.contains(&"density"), "{keys:?}");
}

// Project and lock file.

#[test]
fn the_project_matches_its_description() {
    let project = Project {
        header: header_of_type("rastai.project"),
        name: text("TextCNN sentiment"),
        default_node: text("local"),
    };
    assert_description_matches(&project, "Project");
}

#[test]
fn the_lock_file_and_its_parts_match_their_descriptions() {
    let plugin = LockedPlugin {
        version: text("1.0.0"),
        content_hash: text(HASH),
    };
    let model = LockedModel {
        revision: text("main"),
        model_hash: text(HASH),
    };
    let lock = LockFile {
        header: header_of_type("rastai.lock"),
        environment: LockEnvironment {
            environment_id: text("cuda13"),
            lock_hash: text(HASH),
        },
        plugins: [(text("eval"), plugin.clone())].into_iter().collect(),
        models: [(text("hf:google/gemma-3-1b-it"), model.clone())].into_iter().collect(),
        datasets: map_of(&[("doc_1", HASH)]),
    };
    assert_description_matches(&lock, "LockFile");
    assert_description_matches(&lock.environment, "LockEnvironment");
    assert_description_matches(&plugin, "LockedPlugin");
    assert_description_matches(&model, "LockedModel");
}

// Plugin manifest.

fn filled_command() -> CommandContribution {
    CommandContribution {
        command_id: text("acme_tools.refresh"),
        title: text("Refresh"),
        summary: text("Reload the report."),
        scope: text("plugin:acme_tools"),
        kind: PluginCommandKind::Sync,
        arguments_type: text("RefreshArgs"),
        result_type: text("RefreshResult"),
        basic: true,
        default_shortcut: text("Ctrl+Shift+R"),
        undoable: true,
    }
}

fn filled_contributions() -> PluginContributions {
    let untyped = vec![json_map(json!({"lens_id": "acme_tools.norms"}))];
    PluginContributions {
        commands: vec![filled_command()],
        sections: vec![SectionContribution {
            section_id: text("acme_tools"),
            title: text("Acme"),
            icon: text("flask"),
            order: 40,
            default_layout: text("layouts/acme.json"),
        }],
        panels: vec![PanelContribution {
            panel_id: text("acme_tools.report"),
            title: text("Report"),
            dock_section: text("acme_tools"),
            placement: PanelPlacement::Bottom,
            basic: true,
        }],
        settings_pages: vec![SettingsPageContribution {
            page_id: text("acme_tools.settings"),
            title: text("Acme"),
        }],
        themes: vec![ThemeContribution {
            theme_id: text("acme_tools.night"),
            title: text("Night"),
            tokens_file: text("themes/night.theme.json"),
        }],
        icon_sets: untyped.clone(),
        locales: untyped.clone(),
        macros: untyped.clone(),
        layouts: untyped.clone(),
        keybindings: untyped.clone(),
        templates: untyped.clone(),
        file_types: untyped.clone(),
        importers: untyped.clone(),
        exporters: untyped.clone(),
        converters: untyped.clone(),
        data_sources: untyped.clone(),
        recipes: untyped.clone(),
        reward_functions: untyped.clone(),
        node_types: untyped.clone(),
        event_handlers: vec![EventHandlerContribution {
            event_type: text("checkpoint.saved"),
            command_id: text("acme_tools.refresh"),
        }],
        chat_templates: untyped.clone(),
        tokenizers: untyped.clone(),
        samplers: untyped.clone(),
        sandbox_images: untyped.clone(),
        lenses: untyped.clone(),
        sae_loaders: untyped.clone(),
        metrics: untyped.clone(),
        benchmark_loaders: untyped.clone(),
        adapters: untyped.clone(),
        assistant_skills: untyped.clone(),
        compute_targets: untyped,
    }
}

fn filled_manifest() -> PluginManifest {
    PluginManifest {
        header: header_of_type("rastai.plugin"),
        plugin_id: text("acme_tools"),
        display_name: text("Acme tools"),
        version: text("1.2.0"),
        engines: PluginEngines { rastai: text("^1.0") },
        requires_capabilities: vec![text("commands@1")],
        contributes: filled_contributions(),
        permissions: vec![text("commands:[plugin:acme_tools]")],
        ui: Some(PluginUi {
            entry: text("index.html"),
            kind: PluginUiKind::InProcess,
        }),
        python: Some(PluginPython {
            module: text("acme_tools"),
            lockfile: text("uv.lock"),
        }),
        provider: Some(PluginProvider {
            binaries: map_of(&[("linux-x86_64", "bin/acme")]),
        }),
        dependencies: map_of(&[("psychology", "^1.0")]),
        catalog: text("catalog"),
        experimental: true,
    }
}

#[test]
fn the_plugin_manifest_and_its_parts_match_their_descriptions() {
    let manifest = filled_manifest();
    assert_description_matches(&manifest, "PluginManifest");
    assert_description_matches(&manifest.engines, "PluginEngines");
    let contributes = &manifest.contributes;
    assert_description_matches(contributes, "PluginContributions");
    assert_description_matches(&contributes.commands[0], "CommandContribution");
    assert_description_matches(&contributes.sections[0], "SectionContribution");
    assert_description_matches(&contributes.panels[0], "PanelContribution");
    assert_description_matches(&contributes.settings_pages[0], "SettingsPageContribution");
    assert_description_matches(&contributes.themes[0], "ThemeContribution");
    assert_description_matches(&contributes.event_handlers[0], "EventHandlerContribution");
    assert_description_matches(manifest.ui.as_ref().unwrap(), "PluginUi");
    assert_description_matches(manifest.python.as_ref().unwrap(), "PluginPython");
    assert_description_matches(manifest.provider.as_ref().unwrap(), "PluginProvider");
}

// Theme: every color role set.

fn every_color_role() -> ThemeColors {
    let mut members = serde_json::Map::new();
    for (role, _) in COLOR_ROLES {
        members.insert(text(role), json!("#1f6feb"));
    }
    serde_json::from_value(Value::Object(members)).unwrap()
}

fn filled_theme() -> ThemeDocument {
    let spacing = |steps: &[u32]| ThemeSpacing {
        spacing_px: steps.to_vec(),
    };
    ThemeDocument {
        header: header_of_type("rastai.theme"),
        name: text("Night"),
        base: ThemeBase::Dark,
        colors: every_color_role(),
        typography: ThemeTypography {
            font_family_ui: text("Inter, sans-serif"),
            font_family_mono: text("monospace"),
            font_weights: ThemeFontWeights {
                regular: 400,
                medium: 500,
                bold: 700,
            },
            font_sizes_px: ThemeFontSizes {
                xs: 11,
                sm: 12,
                md: 14,
                lg: 16,
                xl: 20,
                xxl: Some(32),
            },
            line_heights: ThemeLineHeights {
                body: 1.5,
                heading: 1.25,
                code: 1.4,
            },
        },
        density: ThemeDensity {
            comfortable: spacing(&[0, 4, 8, 16]),
            compact: spacing(&[0, 2, 4, 8]),
        },
        radius_px: ThemeRadius {
            small: 2,
            medium: 4,
            large: 8,
        },
        motion: ThemeMotion {
            fast_ms: 120,
            slow_ms: 240,
            easing: text("ease-out"),
        },
        focus_ring: ThemeFocusRing {
            width_px: 2,
            offset_px: 2,
        },
        elevation: ThemeElevation {
            level_1: text("0 1px 2px black"),
            level_2: text("0 2px 8px black"),
            level_3: text("0 8px 24px black"),
        },
    }
}

#[test]
fn the_theme_and_every_token_group_match_their_descriptions() {
    let theme = filled_theme();
    assert_description_matches(&theme, "ThemeDocument");
    assert_description_matches(&theme.colors, "ThemeColors");
    assert_description_matches(&theme.typography, "ThemeTypography");
    assert_description_matches(&theme.typography.font_weights, "ThemeFontWeights");
    assert_description_matches(&theme.typography.font_sizes_px, "ThemeFontSizes");
    assert_description_matches(&theme.typography.line_heights, "ThemeLineHeights");
    assert_description_matches(&theme.density, "ThemeDensity");
    assert_description_matches(&theme.density.comfortable, "ThemeSpacing");
    assert_description_matches(&theme.radius_px, "ThemeRadius");
    assert_description_matches(&theme.motion, "ThemeMotion");
    assert_description_matches(&theme.focus_ring, "ThemeFocusRing");
    assert_description_matches(&theme.elevation, "ThemeElevation");
}

#[test]
fn every_color_role_is_set_in_the_filled_theme() {
    // A role missing from ThemeColors would fail to read back above; one missing from COLOR_ROLES would be left
    // unset here and dropped from the written value.
    let written = serde_json::to_value(every_color_role()).unwrap();
    assert_eq!(written.as_object().unwrap().len(), COLOR_ROLES.len());
}

// ModelSpec: every optional part set, and every op attributes type with its optional attributes set.

fn filled_blocks() -> BTreeMap<String, ModelGraph> {
    let mut blocks = BTreeMap::new();
    blocks.insert(
        text("decoder_layer"),
        ModelGraph {
            nodes: vec![GraphNode {
                node_id: text("norm"),
                op: text("rms_norm"),
                label: text(""),
                attributes: BTreeMap::new(),
                train_mode: TrainMode::Train,
                observe: true,
                block_ref: None,
                repeat: None,
            }],
            edges: Vec::new(),
        },
    );
    blocks
}

fn filled_graph() -> ModelGraph {
    let mut attributes = BTreeMap::new();
    attributes.insert(text("embedding_size"), json!(128));
    ModelGraph {
        nodes: vec![
            GraphNode {
                node_id: text("embedding"),
                op: text("embedding"),
                label: text("Embedding"),
                attributes,
                train_mode: TrainMode::Freeze,
                observe: false,
                block_ref: None,
                repeat: None,
            },
            GraphNode {
                node_id: text("layers"),
                op: text("block"),
                label: text("Layers"),
                attributes: BTreeMap::new(),
                train_mode: TrainMode::Train,
                observe: true,
                block_ref: Some(text("decoder_layer")),
                repeat: Some(2),
            },
        ],
        edges: vec![GraphEdge {
            from_node: text("embedding"),
            to_node: text("concat"),
            to_input: 1,
        }],
    }
}

fn filled_model() -> ModelSpec {
    let mut placement = BTreeMap::new();
    placement.insert(text("embedding"), 0);
    let blocks = filled_blocks();
    ModelSpec {
        header: header_of_type("rastai.model"),
        graph: filled_graph(),
        inputs: vec![InputRange {
            name: text("tokens"),
            range: InputSpan { start: 0, end: 128 },
            encoder_node: text("embedding"),
        }],
        outputs: vec![OutputHead {
            name: text("logits"),
            graph_node: text("classifier"),
        }],
        objective: Some(Objective {
            kind: ObjectiveKind::Classification,
            settings: json_map(json!({"label_smoothing": 0.1})),
        }),
        defaults: ModelDefaults {
            dtype: ModelDtype::Bf16,
            sequence_length: 128,
            batch_size: 64,
        },
        blocks,
        weights: vec![WeightsSource {
            source: text("hf:google/gemma-3-1b-it@main"),
            family: text("gemma3"),
            name_mapping: map_of(&[("model.embed_tokens.weight", "embedding.weight")]),
            prefix: text("encoder."),
        }],
        placement,
    }
}

#[test]
fn the_model_spec_and_its_parts_match_their_descriptions() {
    let model = filled_model();
    assert_description_matches(&model, "ModelSpec");
    assert_description_matches(&model.graph, "ModelGraph");
    // The block instance has every field set; the embedding node leaves out the block fields.
    assert_description_matches(&model.graph.nodes[1], "GraphNode");
    assert_description_matches(&model.blocks["decoder_layer"], "ModelGraph");
    assert_description_matches(&model.graph.edges[0], "GraphEdge");
    assert_description_matches(&model.inputs[0], "InputRange");
    assert_description_matches(&model.inputs[0].range, "InputSpan");
    assert_description_matches(&model.outputs[0], "OutputHead");
    assert_description_matches(model.objective.as_ref().unwrap(), "Objective");
    assert_description_matches(&model.defaults, "ModelDefaults");
    assert_description_matches(&model.weights[0], "WeightsSource");
}

#[test]
fn every_op_attributes_type_matches_its_description() {
    let embedding = EmbeddingAttributes {
        vocab_size: 25000,
        embedding_size: 128,
        scale: 11.3,
    };
    assert_description_matches(&embedding, "EmbeddingAttributes");
    let conv = Conv1dAttributes {
        in_channels: 128,
        out_channels: 64,
        kernel_size: 4,
        stride: 2,
        padding: 2,
        dilation: 3,
        bias: false,
    };
    assert_description_matches(&conv, "Conv1dAttributes");
    let pool = PoolAttributes {
        mode: PoolMode::Mean,
        kernel_size: Some(3),
        stride: Some(2),
    };
    assert_description_matches(&pool, "PoolAttributes");
    let linear = LinearAttributes {
        in_features: 64,
        out_features: 32,
        bias: false,
    };
    assert_description_matches(&linear, "LinearAttributes");
    assert_description_matches(&DropoutAttributes { probability: 0.5 }, "DropoutAttributes");
    let activation = ActivationAttributes {
        function: ActivationFunction::Gelu,
    };
    assert_description_matches(&activation, "ActivationAttributes");
    assert_description_matches(&ConcatAttributes { axis: -2 }, "ConcatAttributes");
    let head = ClassifierHeadAttributes {
        in_features: 64,
        class_count: 4,
        bias: false,
    };
    assert_description_matches(&head, "ClassifierHeadAttributes");
}

#[test]
fn every_decoder_op_attributes_type_matches_its_description() {
    let norm = RmsNormAttributes {
        size: 2048,
        scale_offset: true,
        scale_after_cast: true,
        epsilon: 1e-6,
    };
    assert_description_matches(&norm, "RmsNormAttributes");
    let layer_norm = LayerNormAttributes {
        size: 64,
        bias: false,
        epsilon: 1e-5,
    };
    assert_description_matches(&layer_norm, "LayerNormAttributes");
    let rope = RopeSettings {
        base: 500000.0,
        scaling: RopeScaling::Yarn,
        factor: 4.0,
        original_max_position: 8192,
        low_freq_factor: 1.0,
        high_freq_factor: 4.0,
        beta_fast: 32.0,
        beta_slow: 1.0,
    };
    assert_description_matches(&rope, "RopeSettings");
    let attention = AttentionAttributes {
        variant: AttentionVariant::Sliding,
        hidden_size: 1152,
        head_count: 4,
        kv_head_count: Some(1),
        head_dim: 256,
        window: Some(512),
        qk_norm: true,
        qk_norm_scale_offset: true,
        score_scale: Some(0.0625),
        rope: Some(rope),
    };
    assert_description_matches(&attention, "AttentionAttributes");
    let feed_forward = FeedForwardAttributes {
        variant: FeedForwardVariant::Gated,
        hidden_size: 1152,
        intermediate_size: 6912,
        activation: ActivationFunction::GeluTanh,
    };
    assert_description_matches(&feed_forward, "FeedForwardAttributes");
    assert_description_matches(&ResidualAddAttributes {}, "ResidualAddAttributes");
    let unembed = UnembedAttributes {
        hidden_size: 1152,
        vocab_size: 262144,
        tied: true,
        final_softcap: Some(30.0),
    };
    assert_description_matches(&unembed, "UnembedAttributes");
}

// Every registered document type is covered above.

#[test]
fn every_document_type_has_a_case_here() {
    let covered = [
        "RunRecord",
        "ResumeState",
        "SettingsDocument",
        "Project",
        "LockFile",
        "PluginManifest",
        "ThemeDocument",
        "ModelSpec",
    ];
    let registered: Vec<&str> = DOCUMENT_TYPES
        .iter()
        .map(|row: &DocumentType| row.description_name)
        .collect();
    assert_eq!(registered, covered);
}

/// True when the type is some core command's arguments.
fn is_command_arguments(type_name: &str) -> bool {
    COMMAND_TYPES
        .iter()
        .any(|row| (row.describe_arguments)().name == type_name)
}

// ---- The core commands' argument and result types (M1-22), one test per area ----

fn filled_job() -> JobSummary {
    JobSummary {
        job_id: "job_01J".to_string(),
        run_id: "run_01J".to_string(),
        node_id: "node_01J".to_string(),
        kind: "train".to_string(),
        state: "failed".to_string(),
        error_code: "RRS-J1002".to_string(),
    }
}

fn filled_node() -> NodeSummary {
    NodeSummary {
        node_id: "node_01J".to_string(),
        name: "workstation".to_string(),
        transport: "ssh".to_string(),
        address: "ada@gpu-box".to_string(),
        state: "connected".to_string(),
        protocol_version: 1,
        capabilities: vec!["fast_runtime".to_string()],
        last_heartbeat_unix_ms: 1_760_000_000_000,
    }
}

#[test]
fn the_system_types_match_their_descriptions() {
    assert_description_matches(&SystemStatusArgs {}, "SystemStatusArgs");
    let status = SystemStatusResult {
        app_version: "0.1.0".to_string(),
        plugin_api_version: "0.1.0".to_string(),
        node_protocol_version: 1,
        worker_protocol_version: 1,
        api_packages: vec!["rastai.commands.v1".to_string()],
        nodes: vec![filled_node()],
    };
    assert_description_matches(&status, "SystemStatusResult");
    assert_description_matches(&SystemShutdownArgs {}, "SystemShutdownArgs");
    let shutdown = SystemShutdownResult {
        running_job_ids: vec!["job_01J".to_string()],
    };
    assert_description_matches(&shutdown, "SystemShutdownResult");
}

#[test]
fn the_command_types_match_their_descriptions() {
    let arguments = CommandListArgs {
        section: "training".to_string(),
        include_experimental: true,
        basic_only: true,
    };
    assert_description_matches(&arguments, "CommandListArgs");
    let result = CommandListResult {
        commands: vec![json!({"commandId": "system.status", "kind": "COMMAND_KIND_SYNC"})],
    };
    assert_description_matches(&result, "CommandListResult");
}

#[test]
fn the_job_types_match_their_descriptions() {
    assert_description_matches(&filled_job(), "JobSummary");
    let list = JobListArgs {
        run_id: "run_01J".to_string(),
        state: "running".to_string(),
    };
    assert_description_matches(&list, "JobListArgs");
    let jobs = JobListResult {
        jobs: vec![filled_job()],
    };
    assert_description_matches(&jobs, "JobListResult");
    let job_id = "job_01J".to_string();
    assert_description_matches(&JobGetArgs { job_id: job_id.clone() }, "JobGetArgs");
    assert_description_matches(&JobGetResult { job: filled_job() }, "JobGetResult");
    assert_description_matches(&JobCancelArgs { job_id }, "JobCancelArgs");
    assert_description_matches(&JobCancelResult { job: filled_job() }, "JobCancelResult");
}

#[test]
fn the_train_types_match_their_descriptions() {
    let arguments = TrainStartArgs {
        recipe: "classification".to_string(),
        design_path: "designs/textcnn.rrsmodel".to_string(),
        dataset_path: "data/sentiment.rrsdata".to_string(),
        eval_suite_ids: vec!["evals/facts.rrseval".to_string()],
    };
    assert_description_matches(&arguments, "TrainStartArgs");
    let plan = TrainingPlan {
        recipe: "classification".to_string(),
        method: "full".to_string(),
        dtype: "fp32".to_string(),
        gpu_indices: vec![0],
        micro_batch: 32,
        gradient_accumulation: 1,
        sequence_length: 128,
        memory_estimate_bytes: 1 << 30,
        time_estimate_seconds: 90,
    };
    assert_description_matches(&plan, "TrainingPlan");
    let result = TrainStartResult {
        run_id: "run_01J".to_string(),
        plan: plan.clone(),
    };
    assert_description_matches(&result, "TrainStartResult");
    let job_arguments = TrainJobArgs {
        start_arguments: arguments,
        plan,
        max_steps: 200,
        seed: 7,
    };
    assert_description_matches(&job_arguments, "TrainJobArgs");
}

#[test]
fn the_settings_types_match_their_descriptions() {
    let get = SettingsGetArgs {
        key: "ui.theme".to_string(),
    };
    assert_description_matches(&get, "SettingsGetArgs");
    let source = SettingKeySource {
        key: "ui.theme".to_string(),
        source: "project".to_string(),
        project_folder: "/home/ada/projects/sentiment".to_string(),
    };
    assert_description_matches(&source, "SettingKeySource");
    let effective = SettingsGetResult {
        values: json!({"ui": {"theme": "dark"}}),
        sources: vec![source],
    };
    assert_description_matches(&effective, "SettingsGetResult");
    let set = SettingsSetArgs {
        key: "ui.theme".to_string(),
        value: json!("dark"),
        level: "user".to_string(),
    };
    assert_description_matches(&set, "SettingsSetArgs");
    let set_result = SettingsSetResult {
        key: "ui.theme".to_string(),
        value: json!("dark"),
        source: "user".to_string(),
    };
    assert_description_matches(&set_result, "SettingsSetResult");
}

#[test]
fn the_token_types_match_their_descriptions() {
    assert_description_matches(&TokenLoginCodeCreateArgs {}, "TokenLoginCodeCreateArgs");
    let login_code = TokenLoginCodeCreateResult {
        code: "f3c9a1".to_string(),
        expires_unix_ms: 1_760_000_060_000,
        http_port: 47_820,
    };
    assert_description_matches(&login_code, "TokenLoginCodeCreateResult");
    let create = TokenCreateArgs {
        name: "claude-desktop".to_string(),
        preset: "mcp-default".to_string(),
        scopes: vec!["training".to_string()],
    };
    assert_description_matches(&create, "TokenCreateArgs");
    let created = TokenCreateResult {
        token_id: "tok_01J".to_string(),
        name: "claude-desktop".to_string(),
        scopes: vec!["read".to_string(), "chat".to_string()],
        token: "rrs_secret".to_string(),
    };
    assert_description_matches(&created, "TokenCreateResult");
    let summary = TokenSummary {
        token_id: "tok_01J".to_string(),
        name: "navi".to_string(),
        scopes: vec!["chat".to_string()],
        created_unix_ms: 1_760_000_000_000,
        created_by: "token:tok_01H".to_string(),
        revoked_unix_ms: 1_760_000_100_000,
    };
    assert_description_matches(&summary, "TokenSummary");
    let list = TokenListArgs { include_revoked: true };
    assert_description_matches(&list, "TokenListArgs");
    let tokens = TokenListResult { tokens: vec![summary] };
    assert_description_matches(&tokens, "TokenListResult");
    let revoke = TokenRevokeArgs {
        token_id: "tok_01J".to_string(),
    };
    assert_description_matches(&revoke, "TokenRevokeArgs");
    let revoked = TokenRevokeResult {
        token_id: "tok_01J".to_string(),
        revoked_unix_ms: 1_760_000_100_000,
    };
    assert_description_matches(&revoked, "TokenRevokeResult");
}

#[test]
fn the_plugin_types_match_their_descriptions() {
    assert_description_matches(&PluginListArgs {}, "PluginListArgs");
    let plugin = PluginSummary {
        plugin_id: "psychology".to_string(),
        version: "0.1.0".to_string(),
        state: "incompatible".to_string(),
        source: "preinstalled".to_string(),
        granted_permissions: vec!["commands:[psychology]".to_string()],
        manifest: json!({"type": "rastai.plugin", "id": "psychology"}),
        diagnostics: vec![json!({"code": "RRS-P1002", "severity": "SEVERITY_ERROR"})],
    };
    assert_description_matches(&plugin, "PluginSummary");
    let plugins = PluginListResult { plugins: vec![plugin] };
    assert_description_matches(&plugins, "PluginListResult");
}

#[test]
fn the_node_types_match_their_descriptions() {
    assert_description_matches(&filled_node(), "NodeSummary");
    assert_description_matches(&NodeListArgs {}, "NodeListArgs");
    let nodes = NodeListResult {
        nodes: vec![filled_node()],
    };
    assert_description_matches(&nodes, "NodeListResult");
    let status = NodeStatusArgs {
        node_id: "node_01J".to_string(),
    };
    assert_description_matches(&status, "NodeStatusArgs");
    let detail = NodeStatusResult {
        node: filled_node(),
        telemetry: json!({"gpus": []}),
        jobs: vec![filled_job()],
    };
    assert_description_matches(&detail, "NodeStatusResult");
}

/// `secret.list` names each secret's store (contracts 6.5, 8.5, M2-18): one row per name and store, never a value.
#[test]
fn the_secret_types_match_their_descriptions() {
    let set_args = SecretSetArgs {
        name: "hf_token".to_string(),
        value: "hf_example".to_string(),
    };
    assert_description_matches(&set_args, "SecretSetArgs");
    let set = SecretSetResult {
        name: "hf_token".to_string(),
    };
    assert_description_matches(&set, "SecretSetResult");
    let delete = SecretDeleteArgs {
        name: "hf_token".to_string(),
    };
    assert_description_matches(&delete, "SecretDeleteArgs");
    let deleted = SecretDeleteResult {
        name: "hf_token".to_string(),
        removed: true,
    };
    assert_description_matches(&deleted, "SecretDeleteResult");
    assert_description_matches(&SecretListArgs {}, "SecretListArgs");
    let in_keychain = SecretSummary {
        name: "hf_token".to_string(),
        store: "keychain".to_string(),
    };
    let in_file = SecretSummary {
        name: "mysql.lab".to_string(),
        store: "encrypted_file".to_string(),
    };
    assert_description_matches(&in_keychain, "SecretSummary");
    assert_description_matches(&in_file, "SecretSummary");
    let listed = SecretListResult {
        secrets: vec![in_keychain, in_file],
    };
    assert_description_matches(&listed, "SecretListResult");
    let written = serde_json::to_value(&listed).unwrap();
    assert_eq!(
        written,
        json!({"secrets": [
            {"name": "hf_token", "store": "keychain"},
            {"name": "mysql.lab", "store": "encrypted_file"},
        ]}),
        "secret.list writes a name and a store per row and nothing else"
    );
}

/// The First Run's list and inspect types (contracts 6.5, M2-19): a summary with its hash and gated flag, and an
/// inspection with its family, model_type, gated flag, model hash and fit per GPU.
#[test]
fn the_model_types_match_their_descriptions() {
    assert_description_matches(&ModelListArgs {}, "ModelListArgs");
    let summary = ModelSummary {
        model_ref: "hf:google/gemma-3-1b-it@dcc83ea841ab6100d6b47a070329e1ba4cf78752".to_string(),
        source: "hf_cache".to_string(),
        size_bytes: 1_999_811_208,
        license: "gemma".to_string(),
        model_hash: "blake3:1ddbbf9e7ade48fcdbfca73f5f0297600240a53ea6128ccbe0cd9c0bdaf3dac8".to_string(),
        gated: true,
    };
    assert_description_matches(&summary, "ModelSummary");
    let listed = ModelListResult { models: vec![summary] };
    assert_description_matches(&listed, "ModelListResult");
    let inspect_args = ModelInspectArgs {
        model_ref: "hf:google/gemma-3-1b-it".to_string(),
    };
    assert_description_matches(&inspect_args, "ModelInspectArgs");
    let fit = GpuFit {
        gpu_index: 1,
        vram_bytes_needed: 2_299_782_889,
        fits: true,
    };
    assert_description_matches(&fit, "GpuFit");
    let inspected = ModelInspectResult {
        model_ref: "hf:google/gemma-3-1b-it@dcc83ea841ab6100d6b47a070329e1ba4cf78752".to_string(),
        family: "gemma3".to_string(),
        model_type: "gemma3_text".to_string(),
        size_bytes: 1_999_811_208,
        license: "gemma".to_string(),
        gated: true,
        model_hash: "blake3:1ddbbf9e7ade48fcdbfca73f5f0297600240a53ea6128ccbe0cd9c0bdaf3dac8".to_string(),
        replay_twin: "hf:google/gemma-3-1b-it@main".to_string(),
        fits: vec![fit],
        config: json!({"model_type": "gemma3_text", "num_hidden_layers": 26}),
    };
    assert_description_matches(&inspected, "ModelInspectResult");
}

/// The First Run's download types (contracts 6.5, M2-19): the arguments with their planned commit, and a plan with its
/// files' sizes, its license and the disk check.
#[test]
fn the_model_download_types_match_their_descriptions() {
    let file = ModelDownloadFile {
        name: "layer_7/params.safetensors".to_string(),
        url: "https://example.org/layer_7.json".to_string(),
        hash: "blake3:1ddbbf9e7ade48fcdbfca73f5f0297600240a53ea6128ccbe0cd9c0bdaf3dac8".to_string(),
    };
    assert_description_matches(&file, "ModelDownloadFile");
    let download_args = ModelDownloadArgs {
        model_ref: "google/gemma-3-1b-it".to_string(),
        revision: "main".to_string(),
        files: vec![file],
        headers_only: true,
        commit: "dcc83ea841ab6100d6b47a070329e1ba4cf78752".to_string(),
    };
    assert_description_matches(&download_args, "ModelDownloadArgs");
    let plan_file = ModelDownloadPlanFile {
        name: "model.safetensors".to_string(),
        size_bytes: 1_999_811_208,
    };
    assert_description_matches(&plan_file, "ModelDownloadPlanFile");
    let plan = ModelDownloadPlan {
        model_ref: "google/gemma-3-1b-it".to_string(),
        revision: "dcc83ea841ab6100d6b47a070329e1ba4cf78752".to_string(),
        files: vec![plan_file],
        headers_only: true,
        size_bytes: 1_999_811_208,
        download_bytes: 999_905_604,
        free_bytes: 1_099_511_627_776,
        enough_space: true,
        license: "gemma".to_string(),
        license_url: "https://huggingface.co/google/gemma-3-1b-it".to_string(),
        gated: true,
    };
    assert_description_matches(&plan, "ModelDownloadPlan");
    let downloaded = ModelDownloadResult { plan };
    assert_description_matches(&downloaded, "ModelDownloadResult");
}

/// The First Run's hardware and environment commands (contracts 6.5, M2-19): the profile and the environments as
/// protobuf JSON, and an install's plan with the disk check.
#[test]
fn the_hardware_and_environment_types_match_their_descriptions() {
    let hardware_args = SystemHardwareArgs {
        node_id: "node_example".to_string(),
    };
    assert_description_matches(&hardware_args, "SystemHardwareArgs");
    let hardware = SystemHardwareResult {
        node_id: "node_example".to_string(),
        hardware: json!({"cpu_count": 32, "backend": "cuda13"}),
    };
    assert_description_matches(&hardware, "SystemHardwareResult");
    let list_args = SystemEnvListArgs {
        node_id: "node_example".to_string(),
    };
    assert_description_matches(&list_args, "SystemEnvListArgs");
    let listed = SystemEnvListResult {
        environments: vec![json!({"environment_id": "cpu", "ready": false, "expected_download_bytes": "794568294"})],
    };
    assert_description_matches(&listed, "SystemEnvListResult");
    let install_args = SystemEnvInstallArgs {
        node_id: "node_example".to_string(),
        backend: "cpu".to_string(),
    };
    assert_description_matches(&install_args, "SystemEnvInstallArgs");
    let plan = EnvironmentInstallPlan {
        environment_id: "cpu".to_string(),
        backend: "cpu".to_string(),
        lock_hash: "blake3:a76c73298caa55e868782537caf9ea82e9b405937d255601e006956bb886b133".to_string(),
        size_bytes: 794_568_294,
        free_bytes: 1_099_511_627_776,
        ready: true,
        enough_space: true,
    };
    assert_description_matches(&plan, "EnvironmentInstallPlan");
    let installed = SystemEnvInstallResult { plan };
    assert_description_matches(&installed, "SystemEnvInstallResult");
}

/// The First Run's status (contracts 6.8, M2-21): a step with its diagnostic, next command and live job, and a step
/// with nothing to add, whose empty fields are still written and whose detail is left out.
#[test]
fn the_first_run_status_types_match_their_descriptions() {
    let status_args = SystemFirstRunStatusArgs {
        node_id: "node_example".to_string(),
    };
    assert_description_matches(&status_args, "SystemFirstRunStatusArgs");
    let downloading = FirstRunStep {
        step_id: "model".to_string(),
        state: "running".to_string(),
        detail: json!({"code": "RRS-N3010", "severity": "SEVERITY_INFO"}),
        command_id: "job.cancel".to_string(),
        arguments_json: "{\"job_id\":\"job_example\"}".to_string(),
        job_id: "job_example".to_string(),
        progress: 0.25,
    };
    assert_description_matches(&downloading, "FirstRunStep");
    let not_available = FirstRunStep {
        step_id: "sae".to_string(),
        state: "not_available".to_string(),
        ..FirstRunStep::default()
    };
    let written = serde_json::to_value(&not_available).unwrap();
    assert_eq!(
        written,
        json!({"step_id": "sae", "state": "not_available", "command_id": "", "arguments_json": "", "job_id": "", "progress": 0.0}),
        "a step without a detail leaves the field out, never null"
    );
    let status = SystemFirstRunStatusResult {
        node_id: "node_example".to_string(),
        ready: false,
        model_ref: "hf:google/gemma-3-270m-it@main".to_string(),
        steps: vec![downloading, not_available],
    };
    assert_description_matches(&status, "SystemFirstRunStatusResult");
}

// The closed sets of contracts 6.5 are enum fields, so layer 2, the schemas and the generated types all refuse a
// value outside them; a free-text field would let `method: "adapter"` through.
#[test]
fn the_closed_sets_refuse_other_values() {
    let plan = TrainingPlan {
        recipe: "classification".to_string(),
        method: "full".to_string(),
        dtype: "fp32".to_string(),
        ..TrainingPlan::default()
    };
    assert_value_refused(&plan, "TrainingPlan", "method", "adapter");
    assert_value_refused(&plan, "TrainingPlan", "dtype", "int8");
    let plugin = PluginSummary {
        source: "dev".to_string(),
        manifest: json!({}),
        ..PluginSummary::default()
    };
    assert_value_refused(&plugin, "PluginSummary", "source", "downloaded");
    assert_value_refused(&filled_node(), "NodeSummary", "transport", "quic");
    let secret = SecretSummary {
        name: "hf_token".to_string(),
        store: "keychain".to_string(),
    };
    assert_value_refused(&secret, "SecretSummary", "store", "kernel_keyring");
}

/// Writes `value`, replaces one field with `other_text`, and expects layer 2 to report exactly that field.
fn assert_value_refused<T: Serialize>(value: &T, type_name: &str, field_name: &str, other_text: &str) {
    let all_types = describe_all_types();
    let description = find_description(&all_types, type_name).unwrap();
    let check = StructureCheck {
        all_types: &all_types,
        report_unknown_fields: true,
    };
    let mut written = serde_json::to_value(value).unwrap();
    assert_eq!(
        find_mismatches(&written, description, &check),
        vec![],
        "{type_name}: the allowed value should pass"
    );
    written[field_name] = json!(other_text);
    let pointers: Vec<String> = find_mismatches(&written, description, &check)
        .into_iter()
        .map(|mismatch| mismatch.pointer)
        .collect();
    assert_eq!(
        pointers,
        vec![join_pointer("", field_name)],
        "{type_name}.{field_name}: {other_text} should be refused"
    );
}

// The few optional fields that are left out when empty, because the empty text or null isn't a value their
// description allows: they must still read back, and what serde writes must still pass layer 2.
#[test]
fn fields_left_out_when_empty_still_match() {
    let without_level = SettingsSetArgs {
        key: "ui.theme".to_string(),
        value: json!("dark"),
        level: String::new(),
    };
    assert_empty_fields_left_out(&without_level, "SettingsSetArgs", &["level"]);
    let without_preset = TokenCreateArgs {
        name: "navi".to_string(),
        preset: String::new(),
        scopes: vec!["chat".to_string()],
    };
    assert_empty_fields_left_out(&without_preset, "TokenCreateArgs", &["preset"]);
    let without_telemetry = NodeStatusResult {
        node: filled_node(),
        telemetry: Value::Null,
        jobs: Vec::new(),
    };
    assert_empty_fields_left_out(&without_telemetry, "NodeStatusResult", &["telemetry"]);
    let without_objective = ModelSpec {
        objective: None,
        ..filled_model()
    };
    assert_empty_fields_left_out(&without_objective, "ModelSpec", &["objective"]);
    let global_pool = PoolAttributes {
        mode: PoolMode::Max,
        kernel_size: None,
        stride: None,
    };
    assert_empty_fields_left_out(&global_pool, "PoolAttributes", &["kernel_size", "stride"]);
}

fn assert_empty_fields_left_out<T: Serialize + DeserializeOwned + PartialEq + Debug>(
    value: &T,
    type_name: &str,
    left_out: &[&str],
) {
    let all_types = describe_all_types();
    let description = find_description(&all_types, type_name).unwrap();
    let written = serde_json::to_value(value).unwrap();
    for key in left_out {
        assert!(written.get(key).is_none(), "{type_name}: {key} is written");
    }
    let check = StructureCheck {
        all_types: &all_types,
        report_unknown_fields: true,
    };
    assert_eq!(find_mismatches(&written, description, &check), vec![], "{type_name}");
    let read_back: T = serde_json::from_value(written).unwrap();
    assert_eq!(&read_back, value);
}
