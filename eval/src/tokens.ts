import { getEncoding, type Tiktoken } from "js-tiktoken";

/** The tokenizer every count in the eval uses. o200k_base is the encoding the current OpenAI and most open models use. */
export const TOKENIZER = "o200k_base";

let encoder: Tiktoken | undefined;

export function countTokens(text: string): number {
  encoder ??= getEncoding(TOKENIZER);
  return encoder.encode(text).length;
}
