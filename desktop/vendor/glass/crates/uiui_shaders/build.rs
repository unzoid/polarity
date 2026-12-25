//! Translates the WGSL programs to HLSL with naga and compiles them with `fxc.exe`.

use naga::back::{PipelineConstants, hlsl};
use naga::valid::{Capabilities, ValidationFlags, Validator};
use naga::{AddressSpace, ImageClass, ShaderStage, StorageAccess, TypeInner};
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Module {
    files: &'static [&'static str],
    entries: &'static [Entry],
}

struct Entry {
    /// The Rust constant the program is published as.
    name: &'static str,
    entry: &'static str,
    variants: Variants,
}

enum Variants {
    One,
    /// The glass background's switches, one bit each: effects 1, refraction 2, controls 4.
    Glass,
}

const fn one(name: &'static str, entry: &'static str) -> Entry {
    Entry { name, entry, variants: Variants::One }
}

const fn glass(name: &'static str, entry: &'static str) -> Entry {
    Entry { name, entry, variants: Variants::Glass }
}

const MODULES: &[Module] = &[
    Module {
        files: &["Window", "Clip", "Shape"],
        entries: &[
            one("SHAPE_VS", "shape_vertex"),
            one("SHAPE_PS", "shape_fragment"),
            one("SHAPE_INSIDE_PS", "shape_inside_fragment"),
        ],
    },
    Module {
        files: &["Window", "Clip", "Dust"],
        entries: &[one("DUST_VS", "dust_vertex"), one("DUST_PS", "dust_fragment")],
    },
    Module {
        files: &["Window", "Clip", "SurfaceTypes", "Surface"],
        entries: &[
            one("SURFACE_VS", "surface_vertex"),
            one("SURFACE_PS", "surface_fragment"),
            one("SURFACE_INSIDE_PS", "surface_inside_fragment"),
            one("ENLARGED_PS", "enlarged_fragment"),
            one("ENLARGED_INSIDE_PS", "enlarged_inside_fragment"),
            one("BACKDROP_MATRIX_PS", "backdrop_matrix_fragment"),
            one("BELOW_PS", "below_fragment"),
            one("BELOW_LIGHT_PS", "light_fragment"),
            one("DOWNSAMPLE_PS", "downsample_fragment"),
            one("FIELD_BLUR_PS", "field_blur_fragment"),
            one("GAUSSIAN_BLUR_PS", "gaussian_blur_fragment"),
            one("FIELD_RESOLVE_PS", "field_resolve_fragment"),
        ],
    },
    Module {
        files: &["Window", "Clip", "SurfaceTypes", "ipr/SDFElement", "ipr/SDFEffect", "Fine", "Highlight"],
        entries: &[one("HIGHLIGHT_PS", "highlight_fragment"), one("LIGHT_PS", "light_fragment")],
    },
    Module {
        files: &["Window", "Clip", "ipr/Sampling", "ipr/SDFElement", "ipr/Glass", "Fine", "FineGlass"],
        entries: &[
            glass("GLASS_BACKGROUND_FIELD_PS", "glassBackgroundFragment"),
            glass("GLASS_BACKGROUND_ELEMENT_PS", "glassBackgroundSDFFragment"),
            one("GLASS_FOREGROUND_FIELD_PS", "glassForegroundFragment"),
            one("GLASS_FOREGROUND_ELEMENT_PS", "glassForegroundSDFFragment"),
        ],
    },
    Module { files: &["Window", "ipr/SDFElement", "Field"], entries: &[one("FIELD_PS", "field_fragment")] },
    Module {
        files: &["Window", "ipr/SDFElement", "ipr/SDFEffect", "Fine", "ipr/SDFField"],
        entries: &[one("DISPLACEMENT_PS", "sdfGlassDisplacementFragment")],
    },
    Module {
        files: &["Window", "ipr/Sampling", "ipr/VariableBlur"],
        entries: &[
            one("CHAIN_MIRROR_CS", "variableBlurMirrorCopyKernel"),
            one("CHAIN_DOWNSAMPLE_CS", "variableBlurDownsampleKernel"),
        ],
    },
    Module {
        files: &[
            "Window",
            "ipr/Sampling",
            "ipr/AnalyticImage",
            "ipr/ColorOperation",
            "ipr/Filters",
            "Fine",
            "FineDisplacement",
        ],
        entries: &[
            one("COLOR_MATRIX_PS", "colorMatrixFragment"),
            one("DISPLACEMENT_MAP_PS", "displacementMapFragment"),
            one("LUMINANCE_CURVE_PS", "luminanceCurveMapFragment"),
        ],
    },
];

/// What this port changes in IPR's own files: file, text, replacement, how often it occurs.
const PATCHES: &[(&str, &str, &str, usize)] = &[
    // Glass fades and is clipped by the layers above it, like everything else.
    (
        "ipr/Glass",
        "    outerParts: i32,\n    edrScale: f32,\n}",
        "    outerParts: i32,\n    edrScale: f32,\n    opacity: f32,\n    firstClip: u32,\n    clipCount: u32,\n}\n\n\
         fn glassVisibility(p: vec2f) -> f32 {\n    \
         return glassDraw.opacity * clip_coverage(p, glassDraw.firstClip, glassDraw.clipCount);\n}",
        1,
    ),
    // What a pixel shows is the mean of what `Fine.wgsl`'s points in it show.
    (
        "ipr/Glass",
        "@fragment\nfn glassBackgroundFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {",
        "fn glassBackgroundAt(p: vec2f, middle: vec2f) -> vec4f {",
        1,
    ),
    (
        "ipr/Glass",
        "@fragment\nfn glassBackgroundSDFFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {",
        "fn glassBackgroundSDFAt(p: vec2f, middle: vec2f) -> vec4f {",
        1,
    ),
    (
        "ipr/Glass",
        "@fragment\nfn glassForegroundFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {",
        "fn glassForegroundAt(p: vec2f, middle: vec2f) -> vec4f {",
        1,
    ),
    (
        "ipr/Glass",
        "@fragment\nfn glassForegroundSDFFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {",
        "fn glassForegroundSDFAt(p: vec2f, middle: vec2f) -> vec4f {",
        1,
    ),
    ("ipr/Glass", "    let p = position.xy;\n", "", 4),
    (
        "ipr/Filters",
        "@fragment\nfn displacementMapFragment(@builtin(position) position: vec4f) -> @location(0) vec4f {\n    \
         let p = position.xy;",
        "fn displacedAt(p: vec2f, middle: vec2f) -> vec4f {",
        1,
    ),
    // Only the bend is averaged. What is not bent keeps every pixel as it is.
    ("ipr/Filters", "samplePosition = p +", "samplePosition = middle +", 1),
    ("ipr/Glass", "glassSourcePoint(p)", "glassSourcePoint(middle)", 4),
    // `pack` in glass.rs always turns these off. What a shader never does still slows it down.
    ("ipr/Glass", "background.aberrationAmount != 0.0", "false", 1),
    ("ipr/Glass", "background.shadowContribution > kGlassEpsilon", "false", 1),
    ("ipr/Glass", "background.holdingToneOpacity > 0.0", "false", 1),
    ("ipr/Glass", "glassExtension.clampLimit > 0.0", "false", 1),
    // Each point has its own share of the pixel, so an edge is as wide as when it was drawn at once.
    ("ipr/Glass", " fwidth(d);", " fineWidth(d);", 1),
    ("ipr/Glass", "max(fwidth(", "max(fineWidth(", 2),
    ("ipr/SDFEffect", "fwidth(depth)", "fineWidth(depth)", 1),
    // A point without light still counts in the mean of its pixel.
    ("ipr/SDFEffect", "discard;", "return vec4f(0.0);", 4),
    // IPR's targets start at the window's corner, this port's anywhere.
    ("ipr/SDFField", " position.xy", " window_pixel(position)", 4),
    ("ipr/VariableBlur", " position.xy", " window_pixel(position)", 1),
    ("ipr/Filters", " position.xy", " window_pixel(position)", 7),
];

struct Job {
    name: String,
    stage: ShaderStage,
    entry: String,
    source: PathBuf,
    object: PathBuf,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=wgsl");
    println!("cargo:rerun-if-env-changed=GPUI_FXC_PATH");

    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("wgsl");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let windows = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    println!("cargo:rustc-check-cfg=cfg(wgsl)");
    if !windows || env::var_os("CARGO_FEATURE_WGSL").is_some() {
        println!("cargo:rustc-cfg=wgsl");
    }

    let mut table = String::new();
    let mut jobs = Vec::new();
    for (index, module) in MODULES.iter().enumerate() {
        translate(index, module, &root, &out, &mut jobs, &mut table);
    }
    let sources: Vec<_> = (0..MODULES.len())
        .map(|index| format!("include_str!(concat!(env!(\"OUT_DIR\"), \"/{index}.wgsl\"))"))
        .collect();
    writeln!(
        table,
        "/// The WGSL of the programs.\n#[cfg(wgsl)]\npub static MODULES: &[&str] = &[{}];",
        sources.join(", ")
    )
    .unwrap();
    if windows && cfg!(windows) {
        compile(&jobs);
    } else {
        for job in &jobs {
            fs::write(&job.object, []).unwrap();
        }
    }
    fs::write(out.join("programs.rs"), table).unwrap();
}

fn translate(index: usize, module: &Module, root: &Path, out: &Path, jobs: &mut Vec<Job>, table: &mut String) {
    let mut code = "diagnostic(off, derivative_uniformity);\n".to_string();
    for file in module.files {
        let path = root.join(format!("{file}.wgsl"));
        let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut text = text.replace("\r\n", "\n");
        for (_, old, new, count) in PATCHES.iter().filter(|patch| patch.0 == *file) {
            assert_eq!(text.matches(old).count(), *count, "{file} no longer has {old:?} as often");
            text = text.replace(old, new);
        }
        code.push_str(&text);
    }
    let code = code.replace("CHAIN_FORMAT", "rgba8unorm");
    let label = module.files.join(" + ");
    let parsed = naga::front::wgsl::parse_str(&code).unwrap_or_else(|e| panic!("{label}: {}", e.emit_to_string(&code)));
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&parsed)
        .unwrap_or_else(|e| panic!("{label}: {}", e.emit_to_string(&code)));
    fs::write(out.join(format!("{index}.wgsl")), &code).unwrap();

    for entry in module.entries {
        let point = parsed
            .entry_points
            .iter()
            .find(|point| point.name == entry.entry)
            .unwrap_or_else(|| panic!("{label} has no entry point {}", entry.entry));
        let variants: Vec<(String, PipelineConstants)> = match entry.variants {
            Variants::One => vec![(entry.name.to_string(), PipelineConstants::default())],
            Variants::Glass => (0..8u32)
                .map(|bits| {
                    let constants = [("enableEffects", 1), ("enableRefraction", 2), ("enableControls", 4)]
                        .into_iter()
                        .map(|(name, bit)| (name.to_string(), f64::from(u32::from(bits & bit != 0))))
                        .collect();
                    (format!("{}_{bits}", entry.name), constants)
                })
                .collect(),
        };
        for (name, constants) in &variants {
            let (text, function) = to_hlsl(&parsed, &info, point.stage, entry.entry, constants, name);
            let source = out.join(format!("{name}.hlsl"));
            fs::write(&source, text).unwrap();
            jobs.push(Job {
                name: name.clone(),
                stage: point.stage,
                entry: function,
                source,
                object: out.join(format!("{name}.cso")),
            });
        }
        let stage = match point.stage {
            ShaderStage::Vertex => "Vertex",
            ShaderStage::Fragment => "Pixel",
            _ => "Compute",
        };
        let place = parsed.entry_points.iter().position(|point| point.name == entry.entry).unwrap();
        let bindings = bindings(&parsed, info.get_entry_point(place));
        let programs: Vec<String> = variants
            .iter()
            .map(|(name, constants)| {
                let mut constants: Vec<_> = constants.iter().map(|(name, value)| format!("(\"{name}\", {value:?})")).collect();
                constants.sort();
                let wgsl = format!(
                    "#[cfg(wgsl)] wgsl: Wgsl {{ module: {index}, entry: \"{}\", constants: &[{}], bindings: &[{bindings}] }}",
                    entry.entry,
                    constants.join(", ")
                );
                format!(
                    "Program {{ name: \"{name}\", stage: Stage::{stage}, dxbc: include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{name}.cso\")), {wgsl} }}"
                )
            })
            .collect();
        match entry.variants {
            Variants::One => writeln!(table, "pub static {}: Program = {};", entry.name, programs[0]),
            Variants::Glass => writeln!(table, "pub static {}: [Program; 8] = [{}];", entry.name, programs.join(", ")),
        }
        .unwrap();
    }
}

/// What an entry point reads and writes, as the constants of `Binding`.
fn bindings(module: &naga::Module, info: &naga::valid::FunctionInfo) -> String {
    let used = module.global_variables.iter().filter(|(handle, _)| !info[*handle].is_empty());
    let mut all: Vec<_> = used
        .filter_map(|(_, global)| {
            let kind = match global.space {
                AddressSpace::Storage { .. } => "Buffer",
                _ => match module.types[global.ty].inner {
                    TypeInner::Sampler { .. } => "Sampler",
                    TypeInner::Image { class: ImageClass::Storage { .. }, .. } => "Written",
                    _ => "Texture",
                },
            };
            Some((global.binding?.binding, kind))
        })
        .collect();
    all.sort();
    all.iter().map(|(number, kind)| format!("({number}, Binding::{kind})")).collect::<Vec<_>>().join(", ")
}

fn to_hlsl(
    module: &naga::Module,
    info: &naga::valid::ModuleInfo,
    stage: ShaderStage,
    entry: &str,
    constants: &PipelineConstants,
    name: &str,
) -> (String, String) {
    let (module, info) =
        naga::back::pipeline_constants::process_overrides(module, info, Some((stage, entry)), constants)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
    let target = |register| hlsl::BindTarget {
        space: 0,
        register,
        binding_array_size: None,
        dynamic_storage_buffer_offsets_index: None,
        restrict_indexing: false,
    };
    let mut binding_map = hlsl::BindingMap::default();
    let mut taken = Vec::new();
    for (_, global) in module.global_variables.iter() {
        let Some(binding) = global.binding else { continue };
        let class = match global.space {
            AddressSpace::Storage { access } if access.contains(StorageAccess::STORE) => 'u',
            AddressSpace::Storage { .. } => 't',
            AddressSpace::Handle => match module.types[global.ty].inner {
                TypeInner::Sampler { .. } => 's',
                TypeInner::Image { class: ImageClass::Storage { .. }, .. } => 'u',
                _ => 't',
            },
            _ => panic!("{name}: uniform buffers are not used"),
        };
        assert!(!taken.contains(&(class, binding.binding)), "{name}: two resources at {class}{}", binding.binding);
        taken.push((class, binding.binding));
        binding_map.insert(binding, target(binding.binding));
    }
    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_0,
        binding_map,
        fake_missing_bindings: false,
        special_constants_binding: Some(target(0)),
        sampler_buffer_binding_map: (0..4)
            .map(|group| (hlsl::SamplerIndexBufferKey { group }, target(100 + group)))
            .collect(),
        zero_initialize_workgroup_memory: false,
        restrict_indexing: false,
        force_loop_bounding: false,
        ..Default::default()
    };
    let pipeline = hlsl::PipelineOptions { entry_point: Some((stage, entry.to_string())), ..Default::default() };
    let mut text = String::new();
    let reflection = hlsl::Writer::new(&mut text, &options, &pipeline)
        .write(&module, &info, None)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let function = reflection.entry_point_names.into_iter().find_map(Result::ok).unwrap_or_else(|| entry.to_string());
    (to_shader_model_5(&text), function)
}

/// naga writes samplers as an index into a bindless heap and constants as `ConstantBuffer<T>`, which
/// both need shader model 5.1. Direct3D 11 stops at 5.0, so they become plain registers.
fn to_shader_model_5(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("SamplerState nagaSamplerHeap[")
            || trimmed.starts_with("SamplerComparisonState nagaComparisonSamplerHeap[")
            || (trimmed.starts_with("StructuredBuffer<uint> nagaGroup") && trimmed.contains("SamplerIndexArray"))
        {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("static const SamplerState ")
            && let Some((name, _)) = rest.split_once(" = ")
            && let Some(open) = rest.rfind('[')
        {
            let register: String = rest[open + 1..].chars().take_while(char::is_ascii_digit).collect();
            writeln!(out, "SamplerState {name} : register(s{register});").unwrap();
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("ConstantBuffer<NagaConstants> _NagaConstants: ") {
            let register = rest.trim_end_matches(';');
            writeln!(out, "cbuffer NagaConstantsBlock : {register} {{ NagaConstants _NagaConstants; }}").unwrap();
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn compile(jobs: &[Job]) {
    let fxc = find_fxc();
    let next = AtomicUsize::new(0);
    let errors = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let profile = match job.stage {
                        ShaderStage::Vertex => "vs_5_0",
                        ShaderStage::Fragment => "ps_5_0",
                        _ => "cs_5_0",
                    };
                    let output = Command::new(&fxc)
                        .args(["/nologo", "/O3", "/T", profile, "/E", &job.entry, "/Fo"])
                        .arg(&job.object)
                        .arg(&job.source)
                        .output()
                        .unwrap_or_else(|e| panic!("{}: {e}", fxc.display()));
                    if !output.status.success() {
                        let text = String::from_utf8_lossy(&output.stderr);
                        let lines: Vec<_> = text.lines().filter(|line| line.contains("error")).take(6).collect();
                        errors.lock().unwrap().push(format!("{}: {}", job.name, lines.join(" | ")));
                    }
                }
            });
        }
    });
    let errors = errors.into_inner().unwrap();
    assert!(errors.is_empty(), "fxc failed:\n{}", errors.join("\n"));
}

fn find_fxc() -> PathBuf {
    if let Some(path) = env::var_os("GPUI_FXC_PATH").map(PathBuf::from).filter(|path| path.is_file()) {
        return path;
    }
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    find_msvc_tools::find_windows_sdk(&arch)
        .and_then(|sdk| sdk.path().map(|directory| directory.join("fxc.exe")).find(|path| path.is_file()))
        .expect("fxc.exe was not found. Install the Windows SDK or set GPUI_FXC_PATH.")
}
