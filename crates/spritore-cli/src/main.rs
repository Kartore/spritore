#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use spritore::{
	BuildOptions, Error, RenderOptions, RenderedIcon, build_sprite_sheet, render_icon_with_options,
	try_index_to_json, validate_icon,
};

const USAGE: &str = concat!(
	"Usage: spritore build <svg-dir> -o <out-dir> ",
	"[--name sprite] [--ratio 1,2] [--fast] [--sdf] [--skip-invalid]",
);

#[derive(Parser)]
#[command(name = "spritore", about = "MapLibre sprite generator")]
struct Cli {
	#[command(subcommand)]
	command: Command,
}

#[derive(Subcommand)]
enum Command {
	/// Builds PNG and JSON sprite assets from a directory of SVG icons.
	Build(BuildArgs),
}

#[derive(Args)]
struct BuildArgs {
	/// Directory containing .svg files.
	#[arg(value_name = "SVG_DIR")]
	svg_dir: PathBuf,
	/// Directory to receive the generated assets.
	#[arg(short = 'o', long = "output", value_name = "OUT_DIR")]
	output_dir: PathBuf,
	/// Base name for generated files.
	#[arg(long, default_value = "sprite")]
	name: String,
	/// Comma-separated pixel ratios.
	#[arg(long, default_value = "1,2")]
	ratio: String,
	/// Prioritizes generation speed over PNG file size.
	#[arg(long)]
	fast: bool,
	/// Skips SVG parse errors instead of failing the build.
	#[arg(long)]
	skip_invalid: bool,
	/// Renders every icon as a MapLibre SDF icon.
	#[arg(long)]
	sdf: bool,
}

struct CliFailure {
	message: String,
	show_usage: bool,
}

impl CliFailure {
	fn runtime(message: impl Into<String>) -> Self {
		Self {
			message: message.into(),
			show_usage: false,
		}
	}

	fn usage(message: impl Into<String>) -> Self {
		Self {
			message: message.into(),
			show_usage: true,
		}
	}
}

struct IconSource {
	file_name: String,
	id: String,
	svg: String,
}

struct BuiltSheet {
	ratio: u8,
	png: Vec<u8>,
	index_json: String,
}

fn main() -> ExitCode {
	let cli = match Cli::try_parse() {
		Ok(cli) => cli,
		Err(error) => {
			let exit_code = error.exit_code();
			if let Err(print_error) = error.print() {
				eprintln!("error: failed to print CLI help: {print_error}");
			}
			return if exit_code == 0 {
				ExitCode::SUCCESS
			} else {
				ExitCode::FAILURE
			};
		}
	};

	match run(cli) {
		Ok(()) => ExitCode::SUCCESS,
		Err(error) => {
			eprintln!("error: {}", error.message);
			if error.show_usage {
				eprintln!("\n{USAGE}");
			}
			ExitCode::FAILURE
		}
	}
}

fn run(cli: Cli) -> Result<(), CliFailure> {
	match cli.command {
		Command::Build(arguments) => build(arguments),
	}
}

fn build(arguments: BuildArgs) -> Result<(), CliFailure> {
	if !arguments.svg_dir.exists() {
		return Err(CliFailure::usage(format!(
			"input directory does not exist: {}",
			arguments.svg_dir.display(),
		)));
	}
	if !arguments.svg_dir.is_dir() {
		return Err(CliFailure::usage(format!(
			"input path is not a directory: {}",
			arguments.svg_dir.display(),
		)));
	}
	validate_output_name(&arguments.name)?;
	let ratios = parse_ratios(&arguments.ratio)?;
	let sources = read_sources(&arguments.svg_dir)?;
	let sources = if arguments.skip_invalid {
		validate_sources(sources)?
	} else {
		sources
	};
	let outputs = if ratios.len() <= 1 {
		ratios
			.iter()
			.map(|&ratio| build_sheet(ratio, &sources, arguments.sdf, arguments.fast))
			.collect::<Result<Vec<_>, _>>()?
	} else {
		std::thread::scope(|scope| {
			let handles: Vec<_> = ratios
				.iter()
				.map(|&ratio| {
					let sources = &sources;
					scope.spawn(move || build_sheet(ratio, sources, arguments.sdf, arguments.fast))
				})
				.collect();
			handles
				.into_iter()
				.map(|handle| {
					handle.join().unwrap_or_else(|_| {
						Err(CliFailure::runtime("sprite build worker panicked"))
					})
				})
				.collect::<Result<Vec<_>, _>>()
		})?
	};

	write_outputs(&arguments.output_dir, &arguments.name, &outputs)
}

fn build_sheet(
	ratio: u8,
	sources: &[IconSource],
	sdf: bool,
	fast: bool,
) -> Result<BuiltSheet, CliFailure> {
	let rendered = sources
		.iter()
		.map(|source| render_source(source, ratio, sdf))
		.collect::<Result<Vec<RenderedIcon>, _>>()?;
	let sheet = build_sprite_sheet(&rendered, ratio, BuildOptions { fast })
		.map_err(|error| CliFailure::runtime(error.to_string()))?;
	let index_json =
		try_index_to_json(&sheet.index).map_err(|error| CliFailure::runtime(error.to_string()))?;
	Ok(BuiltSheet {
		ratio,
		index_json,
		png: sheet.png,
	})
}

fn render_source(source: &IconSource, ratio: u8, sdf: bool) -> Result<RenderedIcon, CliFailure> {
	render_icon_with_options(
		&source.id,
		&source.svg,
		ratio,
		RenderOptions {
			sdf,
			..RenderOptions::default()
		},
	)
	.map_err(|error| {
		CliFailure::runtime(format!("failed to render `{}`: {error}", source.file_name,))
	})
}

fn validate_output_name(name: &str) -> Result<(), CliFailure> {
	if name.is_empty() {
		return Err(CliFailure::usage("--name must not be empty"));
	}
	if name.contains('/') || name.contains('\\') {
		return Err(CliFailure::usage("--name must not contain path separators"));
	}
	Ok(())
}

fn parse_ratios(value: &str) -> Result<Vec<u8>, CliFailure> {
	let mut ratios = Vec::new();
	for part in value.split(',') {
		if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
			return Err(invalid_ratio(value));
		}
		let ratio = part.parse::<u16>().map_err(|_| invalid_ratio(value))?;
		if !(1..=u16::from(u8::MAX)).contains(&ratio) {
			return Err(invalid_ratio(value));
		}
		let ratio = ratio as u8;
		if ratios.contains(&ratio) {
			return Err(CliFailure::usage("--ratio values must be unique"));
		}
		ratios.push(ratio);
	}
	Ok(ratios)
}

fn invalid_ratio(value: &str) -> CliFailure {
	CliFailure::usage(format!(
		"invalid --ratio `{value}`: expected comma-separated integers from 1 to 255",
	))
}

fn read_sources(directory: &Path) -> Result<Vec<IconSource>, CliFailure> {
	let entries = fs::read_dir(directory).map_err(|error| {
		CliFailure::runtime(format!(
			"failed to read input directory {}: {error}",
			directory.display(),
		))
	})?;
	let mut files = Vec::new();
	for entry in entries {
		let entry = entry.map_err(|error| {
			CliFailure::runtime(format!(
				"failed to read input directory {}: {error}",
				directory.display(),
			))
		})?;
		let file_type = entry.file_type().map_err(|error| {
			CliFailure::runtime(format!(
				"failed to inspect {}: {error}",
				entry.path().display(),
			))
		})?;
		let path = entry.path();
		if !file_type.is_file() || path.extension() != Some(OsStr::new("svg")) {
			continue;
		}
		let file_name = entry.file_name().into_string().map_err(|_| {
			CliFailure::runtime(format!(
				"SVG filename is not valid UTF-8: {}",
				path.display(),
			))
		})?;
		files.push((file_name, path));
	}
	files.sort_by(|left, right| left.0.cmp(&right.0));
	if files.is_empty() {
		return Err(CliFailure::runtime(format!(
			"no SVG files found in {}",
			directory.display(),
		)));
	}

	let mut ids = BTreeMap::new();
	let mut sources = Vec::with_capacity(files.len());
	for (file_name, path) in files {
		let stem = file_name
			.strip_suffix(".svg")
			.expect("the extension was checked above");
		let id = sanitize_id(stem);
		if let Some(existing) = ids.insert(id.clone(), file_name.clone()) {
			return Err(CliFailure::runtime(format!(
				"icon id collision `{id}` after sanitizing `{existing}` and `{file_name}`",
			)));
		}
		let svg = fs::read_to_string(&path).map_err(|error| {
			CliFailure::runtime(format!("failed to read {}: {error}", path.display()))
		})?;
		sources.push(IconSource { file_name, id, svg });
	}
	Ok(sources)
}

fn sanitize_id(value: &str) -> String {
	value
		.chars()
		.map(|character| {
			if character.is_ascii_alphanumeric() || matches!(character, '_' | '-') {
				character
			} else {
				'-'
			}
		})
		.collect()
}

fn validate_sources(sources: Vec<IconSource>) -> Result<Vec<IconSource>, CliFailure> {
	let mut valid = Vec::with_capacity(sources.len());
	for source in sources {
		match validate_icon(&source.id, &source.svg) {
			Ok(_) => valid.push(source),
			Err(error) if matches!(&error, Error::InvalidSvg { .. }) => {
				eprintln!("skipping `{}`: {error}", source.file_name);
			}
			Err(error) => {
				return Err(CliFailure::runtime(format!(
					"failed to render `{}`: {error}",
					source.file_name,
				)));
			}
		}
	}
	if valid.is_empty() {
		return Err(CliFailure::runtime("no valid SVG files found"));
	}
	Ok(valid)
}

fn write_outputs(directory: &Path, name: &str, outputs: &[BuiltSheet]) -> Result<(), CliFailure> {
	fs::create_dir_all(directory).map_err(|error| {
		CliFailure::runtime(format!(
			"failed to create output directory {}: {error}",
			directory.display(),
		))
	})?;
	let process_id = std::process::id();
	let mut staged: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(outputs.len() * 2);
	let result = (|| -> Result<(), CliFailure> {
		for output in outputs {
			let suffix = if output.ratio == 1 {
				String::new()
			} else {
				format!("@{}x", output.ratio)
			};
			let png_path = directory.join(format!("{name}{suffix}.png"));
			let json_path = directory.join(format!("{name}{suffix}.json"));
			let png_temp = directory.join(format!(".{name}{suffix}.png.{process_id}.tmp"));
			let json_temp = directory.join(format!(".{name}{suffix}.json.{process_id}.tmp"));
			staged.push((png_temp.clone(), png_path));
			staged.push((json_temp.clone(), json_path));
			fs::write(&png_temp, &output.png).map_err(|error| {
				CliFailure::runtime(format!("failed to write {}: {error}", png_temp.display()))
			})?;
			fs::write(&json_temp, output.index_json.as_bytes()).map_err(|error| {
				CliFailure::runtime(format!("failed to write {}: {error}", json_temp.display()))
			})?;
		}
		for (temp, final_path) in &staged {
			fs::rename(temp, final_path).map_err(|error| {
				CliFailure::runtime(format!(
					"failed to replace {}: {error}",
					final_path.display()
				))
			})?;
		}
		Ok(())
	})();
	if result.is_err() {
		for (temp, _) in &staged {
			let _ = fs::remove_file(temp);
		}
	}
	result
}
