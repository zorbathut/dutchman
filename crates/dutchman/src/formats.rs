//! The formats this build knows and what it converts from each.

use dutchman_core::Format;
use serde_json::{json, Value};

pub const SCHEMA: &str = "dutchman.formats/1";

/// What Dutchman can carry from this format.
pub fn converts(format: Format) -> &'static str {
    if format == Format::Iges {
        return "SolidCraft imports IGES itself (File > Import)";
    }
    if format == Format::FreeCadDocument && format.codec_id().is_none() {
        return "left out of this build (the `freecad` feature); release builds convert them: https://dutchmancad.xyz/download";
    }
    if format.needs_module() {
        return "placed parts and flat board layers, through the bundled electronics module (`dutchman-electronics`, bundled with the app and command-line packages; Altium boards and projects, KiCad 9 and 10 boards, file version 20241229 or later; tscircuit boards, `.tsx` built with the tscircuit CLI (`tsci`) when no saved export is available; recognized Gerber fabrication ZIPs)";
    }
    if format.is_drawing() {
        return "a report of what was found; reading the sheets and views isn't supported yet, so no drawing is written";
    }
    if !format.can_convert() {
        return "nothing yet; reading geometry is not supported yet";
    }
    match format {
        Format::FusionArchive => {
            "geometry; feature history when every feature maps; components and mapped joints"
        }
        Format::FusionMultiDocument => {
            "as a Fusion archive, with referenced designs merged in by cadmpeg"
        }
        Format::InventorPart => "geometry; feature history when every feature maps",
        Format::OnshapeBundle => {
            "a root Part Studio plus its captured Derived studios, downloaded with CAD Lifeboat and converted offline; geometry and editable history where features map; assembly instances at their saved positions; fastened, revolute, and slider mates as joints"
        }
        Format::OpenScad => {
            "top-level variables as parameters and the solids as editable history: boxes, cylinders, cones, spheres, extrusions, revolves, patterns, and booleans, with true circles; constructs SolidCraft has no feature for are named in the report"
        }
        Format::InventorAssembly => {
            "placed parts and sub-assemblies, read from their files in the project"
        }
        Format::SolidWorksAssembly => {
            "placed parts and sub-assemblies, read from their files in the project; mates that together fix a rigid, revolute, or slider joint"
        }
        Format::FreeCadDocument => {
            "geometry and components; feature history and joints when they map"
        }
        Format::SolidWorksPart => {
            "geometry; feature history editable up to the first feature that doesn't map yet"
        }
        Format::CreoPart => "geometry; solids and surfaces SolidCraft can import",
        Format::SolidEdgePart | Format::SolidEdgeSheetMetal => {
            "geometry; the feature history isn't read yet, so no history is written"
        }
        Format::AlibrePart => "geometry; sketches and extrusions as editable history where they map",
        Format::AlibreAssembly => {
            "placed components with their grounding, constraints as joints, and configurations, read from the part files beside the assembly; the parts' sketches and extrusions as editable history where they map"
        }
        Format::SolidEdgeAssembly => {
            "placed parts and sub-assemblies, read from their files beside the assembly or in the project; assembly relationships aren't supported yet, so no joints are written"
        }
        Format::EdrawingsPart => {
            "flat-faceted solids rebuilt from the display mesh; no exact curved surfaces, no feature history"
        }
        Format::EdrawingsAssembly => {
            "flat-faceted solids rebuilt from the display mesh, with part placements and names from the one file; no exact curved surfaces, no feature history"
        }
        _ => "geometry through STEP; solids and surfaces SolidCraft can import",
    }
}

/// The text listing.
pub fn text() -> String {
    let mut out = String::new();
    for format in Format::ALL {
        let status = if format.is_drawing() {
            "reports"
        } else if format.can_convert() {
            "converts"
        } else {
            "not yet"
        };
        out.push_str(&format!(
            "{}  {}{}  {status}: {}\n",
            format.name(),
            format.words(),
            format
                .headline_level()
                .map(|level| format!("  {level}"))
                .unwrap_or_default(),
            converts(format)
        ));
    }
    out.push_str("\nFreeCAD TechDraw → SolidCraft drawing (inside the converted .sc: sheets and views) and → DXF (--to dxf): page curves, dimension labels, annotations, and templates; unsupported content reported as Dropped\n");
    out.push_str("\nFusion tool libraries (.tools, .json) convert to CamCraft's .camtools: tool geometry, holder, and cutting data; tools and fields CamCraft has no place for are named in the report\n");
    out.push_str("\nWritten as a SolidCraft design (.sc), or, experimental, as a FreeCAD rebuild macro (.FCMacro, --to freecad)\n");
    out
}

/// The listing as a Markdown table, for the README and docs/formats.md.
pub fn markdown() -> String {
    let mut out =
        String::from("| Format | Files | Reads | Level | Converts |\n|---|---|---|---|---|\n");
    for format in Format::ALL {
        let (name, files) = format
            .name()
            .split_once(" (")
            .map(|(name, files)| (name, files.trim_end_matches(')')))
            .unwrap_or((format.name(), ""));
        let name = if format == Format::UnclassifiedPart {
            "Unidentified part (Creo or NX)"
        } else {
            name
        };
        let files = files
            .split(", ")
            .filter(|file| !file.is_empty())
            .map(|file| format!("`{file}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let reads = if format == Format::Iges {
            "Recognized, not converted".to_owned()
        } else {
            capitalised(format.words())
        };
        let level = match format {
            Format::Iges => None,
            _ => format.headline_level(),
        };
        let converts = if format == Format::Iges {
            "Import it in SolidCraft directly (File > Import)".to_owned()
        } else if format.is_drawing()
            || format.can_convert()
            || format == Format::FreeCadDocument
            || format.needs_module()
        {
            capitalised(converts(format))
        } else {
            "Not yet".to_owned()
        };
        out.push_str(&format!(
            "| {name} | {files} | {reads} | {} | {converts} |\n",
            level.unwrap_or_else(|| "–".to_owned()),
        ));
    }
    out.push_str("\nFreeCAD TechDraw pages are written into the converted SolidCraft design as a drawing (sheets and views), and also convert to DXF (`--to dxf`): page curves, dimension labels, annotations, and templates, with unsupported content reported as Dropped.\n");
    out.push_str("\nFusion tool libraries (`.tools`, `.json`) also convert to CamCraft's `.camtools` (`dutchman library.tools`): tool geometry, holder, and cutting data, with every tool and field CamCraft has no place for named in the report. See docs/camcraft-tools.md.\n");
    out.push_str("\nOutput is a SolidCraft design (`.sc`), or, experimental, a FreeCAD rebuild macro (`.FCMacro`, `--to freecad`).\n");
    out
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The JSON listing.
pub fn json() -> Value {
    let formats: Vec<_> = Format::ALL
        .into_iter()
        .map(|format| {
            json!({
                "id": format.id(), "name": format.name(), "extension": format.extension(),
                "extensions": format.extensions(),
                "level": format.headline_level(),
                "status": if format.is_drawing() { "reports" } else if format.can_convert() { "converts" } else { "not_supported" },
                "words": format.words(), "converts": converts(format),
            })
        })
        .collect();
    json!({"schema": SCHEMA, "ok": true, "formats": formats, "drawings": [{"input": Format::FreeCadDocument.id(), "name": "FreeCAD TechDraw", "output": "dxf", "converts": "page curves, dimension labels, annotations, and templates; unsupported content reported as Dropped"}],
        "tool_libraries": [{"input": "fusion_tool_library", "name": "Fusion tool library", "extensions": ["tools", "json"], "output": "camtools", "converts": "tool geometry, holder, and cutting data; tools and fields CamCraft has no place for are named in the report"}]})
}
