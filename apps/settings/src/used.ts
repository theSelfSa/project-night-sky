// What Project Night Sky counted ("Work · Claude | turn: Volume"), said as people would.

const HOW: Record<string, string> = {
  turn: 'by turning',
  key: 'with a key',
  wheel: 'on a wheel',
  open: 'its wheel opened',
  function: 'adjusted',
  "can't": "couldn't be done there",
}

/** What was used, and where and how. */
export function usedWords(what: string): { name: string; about: string } {
  const at = what.lastIndexOf(' | ')
  const place = at < 0 ? '' : what.slice(0, at)
  const did = at < 0 ? what : what.slice(at + 3)
  const [, kind, label] = /^([^:]+): (.+)$/.exec(did) ?? []
  const how = kind && HOW[kind]
  const name = how ? label : did
  return { name: name.charAt(0).toUpperCase() + name.slice(1), about: [place, how].filter(Boolean).join(', ') }
}
