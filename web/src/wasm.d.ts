declare module "*.wasm" {
  const url: string;
  export default url;
}

declare module "*.txt" {
  /** Where the file is served from (`with { type: "file" }`). */
  const url: string;
  export default url;
}
