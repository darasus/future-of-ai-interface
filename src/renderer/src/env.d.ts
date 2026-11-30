declare module "*.css"

/** A file served as it is, by its address. */
declare module "*?url&no-inline" {
  const url: string
  export default url
}
