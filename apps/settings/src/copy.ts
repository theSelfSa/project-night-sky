/** A copy free of the settings store, to send or to keep for an Undo. */
export const plain = <T,>(value: T): T => (value === undefined ? value : JSON.parse(JSON.stringify(value)))
