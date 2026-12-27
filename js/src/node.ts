import { readFileSync } from "node:fs";

import {
	buildSpriteSheetWithWasm,
	renderIconWithWasm,
	validateIconWithWasm,
} from "./runtime.js";
import type {
	BuildOptions,
	IconSource,
	RenderedIcon,
	RenderIconOptions,
	SpriteSheet,
	ValidateIconOptions,
} from "./types.js";

export type {
	BuildOptions,
	IconSource,
	ImageMetadata,
	RenderedIcon,
	RenderIconOptions,
	SpriteIndexEntry,
	SpriteSheet,
	SpritoreError,
	TextFit,
	ValidateIconOptions,
	WasmInput,
	WasmSource,
} from "./types.js";

const bundledWasm = new URL(
	"../pkg/spritore_wasm_bg.wasm",
	import.meta.url,
);

/**
 * Rasterizes one SVG into straight-alpha RGBA pixels for MapLibre. Pass
 * `{ sdf: true }` to render a signed distance field for a MapLibre SDF icon.
 *
 * The bundled WebAssembly file is loaded automatically on the first API call.
 * The returned plain object is frozen and owns its pixel data.
 *
 * @throws An `Error` when the SVG is invalid or WebAssembly initialization
 * fails.
 */
export function renderIcon(
	id: string,
	svg: string,
	pixelRatio: number,
	options: RenderIconOptions = {},
): Promise<RenderedIcon> {
	const { wasm, ...renderOptions } = options;
	return renderIconWithWasm(
		id,
		svg,
		pixelRatio,
		renderOptions,
		() => wasm ?? readFileSync(bundledWasm),
	);
}

/**
 * Rasterizes SVG icon sources and builds a PNG sprite sheet with its MapLibre
 * index.
 *
 * The bundled WebAssembly file is loaded automatically on the first API call.
 * Duplicate IDs, an empty array, and invalid SVG are errors. The returned
 * plain object, index, and index entries are frozen.
 */
export function buildSpriteSheet(
	icons: readonly IconSource[],
	pixelRatio: number,
	options: BuildOptions = {},
): Promise<SpriteSheet> {
	const { fast, wasm } = options;
	return buildSpriteSheetWithWasm(
		icons,
		pixelRatio,
		fast,
		() => wasm ?? readFileSync(bundledWasm),
	);
}

/**
 * Parses an SVG icon and checks that it has a non-zero size without
 * rasterizing it.
 *
 * The bundled WebAssembly file is loaded automatically on the first API call.
 * Errors carry a `code` property such as `"invalid-svg"` or `"zero-size"`.
 */
export function validateIcon(
	id: string,
	svg: string,
	options: ValidateIconOptions = {},
): Promise<void> {
	const { wasm } = options;
	return validateIconWithWasm(id, svg, () => wasm ?? readFileSync(bundledWasm));
}
