import initWasm, {
	buildSpriteSheet as buildSpriteSheetWasm,
	renderIcon as renderIconWasm,
	validateIcon as validateIconWasm,
	type InitInput,
} from "../pkg/spritore_wasm.js";
import type {
	IconSource,
	ImageMetadata,
	RenderedIcon,
	SpriteIndexEntry,
	SpriteSheet,
	WasmInput,
} from "./types.js";

interface WasmRenderedIcon extends ImageMetadata {
	id: string;
	width: number;
	height: number;
	pixelRatio: number;
	pixels: Uint8Array;
	sdf: boolean;
}

/** wasm に渡す描画オプション (sdf とメタデータ)。undefined のキーは渡さない */
export interface RenderOptionsInput extends ImageMetadata {
	readonly sdf?: boolean;
}

const METADATA_KEYS = [
	"stretchX",
	"stretchY",
	"content",
	"textFitWidth",
	"textFitHeight",
] as const satisfies readonly (keyof ImageMetadata)[];

function definedEntries<T extends object>(value: T): Partial<T> {
	return Object.fromEntries(
		Object.entries(value).filter(([, entry]) => entry !== undefined),
	) as Partial<T>;
}

function validatePixelRatio(pixelRatio: number): void {
	if (
		!Number.isInteger(pixelRatio) ||
		pixelRatio < 1 ||
		pixelRatio > 255
	) {
		throw new RangeError(
			`pixelRatio must be an integer from 1 to 255 (got ${String(pixelRatio)})`,
		);
	}
}

function freezeMetadata(metadata: ImageMetadata): void {
	if (metadata.stretchX !== undefined) {
		for (const range of metadata.stretchX) {
			Object.freeze(range);
		}
		Object.freeze(metadata.stretchX);
	}
	if (metadata.stretchY !== undefined) {
		for (const range of metadata.stretchY) {
			Object.freeze(range);
		}
		Object.freeze(metadata.stretchY);
	}
	if (metadata.content !== undefined) {
		Object.freeze(metadata.content);
	}
}

interface WasmSpriteSheet {
	png: Uint8Array;
	index: Record<string, SpriteIndexEntry>;
	indexJson: string;
}

let initialization: Promise<void> | undefined;

export async function renderIconWithWasm(
	id: string,
	svg: string,
	pixelRatio: number,
	options: RenderOptionsInput,
	wasmInput: () => WasmInput,
): Promise<RenderedIcon> {
	validatePixelRatio(pixelRatio);
	await initializeWasm(wasmInput);
	const wasmOptions = definedEntries({
		sdf: options.sdf,
		stretchX: options.stretchX,
		stretchY: options.stretchY,
		content: options.content,
		textFitWidth: options.textFitWidth,
		textFitHeight: options.textFitHeight,
	});
	const rendered = renderIconWasm(
		id,
		svg,
		pixelRatio,
		Object.keys(wasmOptions).length === 0 ? undefined : wasmOptions,
	) as WasmRenderedIcon;
	const metadata = Object.fromEntries(
		METADATA_KEYS.filter((key) => rendered[key] !== undefined).map((key) => [
			key,
			rendered[key],
		]),
	) as ImageMetadata;
	const icon: RenderedIcon = {
		id: rendered.id,
		width: rendered.width,
		height: rendered.height,
		pixelRatio: rendered.pixelRatio,
		pixels: rendered.pixels,
		sdf: rendered.sdf,
		...metadata,
	};
	freezeMetadata(icon);
	return Object.freeze(icon);
}

export async function buildSpriteSheetWithWasm(
	icons: readonly IconSource[],
	pixelRatio: number,
	fast: boolean | undefined,
	wasmInput: () => WasmInput,
): Promise<SpriteSheet> {
	validatePixelRatio(pixelRatio);
	await initializeWasm(wasmInput);
	const wasmOptions = fast === undefined ? undefined : { fast };
	const sheet = buildSpriteSheetWasm(
		icons,
		pixelRatio,
		wasmOptions,
	) as WasmSpriteSheet;
	return Object.freeze({
		png: sheet.png,
		index: freezeSpriteIndex(sheet.index),
		indexJson: sheet.indexJson,
	});
}

export async function validateIconWithWasm(
	id: string,
	svg: string,
	wasmInput: () => WasmInput,
): Promise<void> {
	await initializeWasm(wasmInput);
	validateIconWasm(id, svg);
}

function initializeWasm(wasmInput: () => WasmInput): Promise<void> {
	if (initialization === undefined) {
		let attempt: Promise<void>;
		attempt = Promise.resolve()
			.then(wasmInput)
			.then((input) =>
				initWasm({ module_or_path: input as InitInput }),
			)
			.then(() => undefined)
			.catch((error: unknown) => {
				if (initialization === attempt) {
					initialization = undefined;
				}
				throw error;
			});
		initialization = attempt;
	}
	return initialization;
}

function freezeSpriteIndex(
	index: Record<string, SpriteIndexEntry>,
): Readonly<Record<string, SpriteIndexEntry>> {
	for (const entry of Object.values(index)) {
		freezeMetadata(entry);
		Object.freeze(entry);
	}
	return Object.freeze(index);
}
