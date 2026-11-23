import { createHash, randomUUID } from "node:crypto";
import { mkdir, readFile, rename, rm, writeFile } from "node:fs/promises";

const baseUrl =
  "https://raw.githubusercontent.com/zibo-chen/ocr-rs/d7d4e4f2f5cebea6d1423fa85fcb5962eb73b38b/models/";
const modelDirectory = new URL("../src-tauri/models/", import.meta.url);
const files = {
  "PP-OCRv6_small_det.mnn": "2c6277abbbddb4c77a790f4650cdd7f8ab33512db38fac372ed5471538070619",
  "PP-OCRv6_small_rec.mnn": "ed59cc294fe2d564bd64f929b5356b70abd0977f99e7e60e3b08cfeef4ef72be",
  "ppocr_keys_v6_small.txt": "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d",
};

await mkdir(modelDirectory, { recursive: true });
for (const [name, expectedHash] of Object.entries(files)) {
  const destination = new URL(name, modelDirectory);
  const existing = await readFile(destination).catch((error) => {
    if (error.code !== "ENOENT") throw error;
  });
  if (existing && createHash("sha256").update(existing).digest("hex") === expectedHash) {
    continue;
  }

  const response = await fetch(new URL(name, baseUrl), { signal: AbortSignal.timeout(60_000) });
  if (!response.ok) throw new Error(`Could not download ${name} (HTTP ${response.status})`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  if (createHash("sha256").update(bytes).digest("hex") !== expectedHash) {
    throw new Error(`SHA-256 mismatch for ${name}`);
  }

  const temporary = new URL(`${name}.${randomUUID()}.tmp`, modelDirectory);
  try {
    await writeFile(temporary, bytes);
    await rename(temporary, destination);
  } finally {
    await rm(temporary, { force: true });
  }
  console.log(`Downloaded ${name}`);
}
