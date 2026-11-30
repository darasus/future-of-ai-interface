/** How long ago something was, the way someone would say it. */
export const ago = (at: number) => {
  const minutes = Math.max(0, Math.round((Date.now() - at) / 60_000))
  if (minutes < 1) return "just now"
  if (minutes < 60) return `${minutes} minute${minutes === 1 ? "" : "s"} ago`
  const hours = Math.round(minutes / 60)
  if (hours < 24) return `${hours} hour${hours === 1 ? "" : "s"} ago`
  const days = Math.round(hours / 24)
  return days < 60 ? `${days} day${days === 1 ? "" : "s"} ago` : `${Math.round(days / 30)} months ago`
}
