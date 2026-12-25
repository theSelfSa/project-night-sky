// Typing lab: the dial's typing (Type, in the System wheel) to try and practise,
// and where its design is tried first (crates/nightsky-engine/src/typing.rs is the
// real one). While this window is in front Project Night Sky only reports the dial, so
// nothing types into other apps.
//
// Held like a mouse: thumb on the two left keys, index and middle on the three
// top keys, ring and little fingers on the two right keys, the knob under the
// palm. The whole of it follows a few rules:
// - The five finger keys put things in. Each holds a group: letters, digits or
//   signs, depending on the layer.
// - Turning the knob chooses and never destroys: it moves a highlight in the
//   bar, moves the cursor, or changes the character just put in.
// - A knob click switches what you are doing and can always be undone; a
//   double click opens the layer bar (abc, letters, 123, #+=).
// - The thumbs are the strong actions: Space takes, Delete removes, holding
//   Space is Enter.
// - Every layer but words lasts until Space, then typing is back to words.
//
// Words layer: one press a letter on the key that holds it. A word Project Night Sky
// knows (common English, Marathi in English letters, or one you typed) comes
// out whole; anything else is guessed letter by letter. The bar offers other
// words, longer ones, and after a space the word you usually type next. Space
// twice ends the sentence, and turning then makes it a comma, ? or !.
// Exact layers (letters, 123, #+=): a caret sits between characters, as in
// any text box. A key puts in its group's first (or likeliest) character at
// the caret and turning changes it; a click lets go of it, and then turning
// moves the caret to fix anything; Delete removes the character before it.
// Holding a letter key makes it a capital, sentences start with one, and names
// keep theirs once learned. Letters are exact, case too: a word put in from
// letters is learned just as it was written.
import { For, Show, createMemo, createSignal, onCleanup, onMount } from 'solid-js'
import { onNightSky } from '../api'
import { Icon, undoable } from '../components/ui'
import { remember } from '../prefs'
import WORDS from '../../../../crates/nightsky-engine/words.txt?raw'
// The commonest English words, most common first: orgtre's
// google-books-ngram-frequency, from English books of 2010 to 2019 (Google Books
// Ngram v3, CC BY 3.0, credited in THIRD-PARTY-NOTICES.md).
import COMMON from '../../../../crates/nightsky-engine/english-10k.txt?raw'
// Names, places, brands, short forms and letters: ranked after the common words.
import PROPER from '../../../../crates/nightsky-engine/names.txt?raw'
// People's names and places (SSA, Census Bureau, GeoNames CC BY 4.0): after those.
import PEOPLE_PLACES from '../../../../crates/nightsky-engine/people-places.txt?raw'
import MARATHI from '../../../../crates/nightsky-engine/marathi.txt?raw'

type Layer = 'words' | 'letters' | 'numbers' | 'symbols'
const LETTERS = ['abcdef', 'ghijkl', 'mnopqr', 'st', "uvwxyz'"]
/** What each finger key holds (top left, top middle, top right, right upper, right lower). */
const GROUPS: Record<Layer, string[]> = {
  words: LETTERS,
  letters: LETTERS,
  // Phone keypad rows, then what goes with numbers.
  numbers: ['123', '456', '789', '0.,', ':-+/%₹'],
  // By meaning: sentences, quotes and brackets, the web, maths, money.
  symbols: ['.,?!;:', `'"()[]`, '@#&_-/', '+=*%<>', '$₹€£|~'],
}
const LAYERS: Layer[] = ['words', 'letters', 'numbers', 'symbols']
const LAYER_NAMES: Record<Layer, string> = { words: 'abc', letters: 'letters', numbers: '123', symbols: '#+=' }
/** What Space twice puts in, then turning picks. */
const PUNCTUATION = ['.', ',', '?', '!']
const LETTER_KEYS = ['top_left', 'top_middle', 'top_right', 'side_right_upper', 'side_right_lower']
const SPACE = 'side_left_upper'
const DELETE = 'side_left_lower'
/** Delete held: letters go after this long, then faster, then whole words. */
const REPEAT_AFTER_MS = 450
const LETTER_REPEAT_MS = 110
const WORDS_AFTER = 8
const WORD_REPEAT_MS = 300
/** Space twice within this long ends the sentence. */
const FULL_STOP_MS = 600
/** Space held this long is Enter (here: the phrase is done). */
const ENTER_HOLD_MS = 600
/** A letter key held this long makes its letter a capital. */
const CAPITAL_HOLD_MS = 450
/** Two knob clicks within this long open the layer bar. */
const DOUBLE_CLICK_MS = 400
/** The dial reports a knob click on release, also after a press and turn. */
const CLICK_AFTER_TURN_MS = 1500
const BAR = 4

const PRACTICE: Record<Language, string[]> = {
  English: [
    'can you send me the file',
    'what time is the meeting tomorrow',
    'thanks that looks great',
    'play some relaxing music',
    'the operation was a success',
    'how do i change my password',
    'remind me to buy milk and bread',
    'good morning have a nice day',
  ],
  Marathi: [
    'majhe naav ram ahe.',
    'tu kasa ahes?',
    'mi ghari yeto',
    'aaj khup kaam ahe',
    'udya bhetu ya',
    'tumhi kuthe ahat?',
    'chal jevayla jaau',
    'thik ahe, nantar bolu',
  ],
  Mixed: [
    'can we meet at 5:30 tomorrow?',
    'it costs 450 rupees, ok?',
    'send it to test@example.com',
    'the code is 482913.',
    'wow, that looks great!',
    'call me on +91 98765 43210',
  ],
}
type Language = 'English' | 'Marathi' | 'Mixed'

const keyOf = (c: string) => LETTERS.findIndex((g) => g.includes(c))
const codeOf = (w: string) => [...w].map(keyOf).join(',')
const STORE = 'nightsky-typing-lab-memory'

const wordList = (list: string) => [...new Set(list.split(/\s+/).filter((w) => w && [...w].every((c) => keyOf(c) >= 0)))]
/** Where the words only Project Night Sky's own list has rank: as if about the thousandth
 * commonest (as typing.rs's OWN_RANK). Books lack words people type often (lol,
 * info, pdf); words both lists have keep the book list's rank. */
const OWN_RANK = 1000
const english = () => {
  const common = wordList(COMMON)
  const known = new Set(common)
  const own = wordList(WORDS).filter((w) => !known.has(w))
  common.splice(Math.min(OWN_RANK, common.length), 0, ...own)
  return [...new Set([...common, ...wordList(PROPER), ...wordList(PEOPLE_PLACES)])]
}
const LISTS = { English: english(), Marathi: wordList(MARATHI) }

/** What the lab learned: how often each word was typed, each word after
 * another, and words typed with capitals (names) as they were written. */
type Memory = { counts: Record<string, number>; pairs: Record<string, number>; forms: Record<string, string> }
const emptyMemory = (): Memory => ({ counts: {}, pairs: {}, forms: {} })

function loadMemory(): Memory {
  try {
    const m = JSON.parse(localStorage.getItem(STORE) ?? 'null')
    if (m && m.counts && m.pairs) return { forms: {}, ...m }
  } catch {
    // Start fresh.
  }
  return emptyMemory()
}

/** Letter counts after the two letters before ('^' starts a word). */
function letterModel(words: string[]) {
  const m = new Map<string, number>()
  const add = (k: string, n: number) => m.set(k, (m.get(k) ?? 0) + n)
  for (const w of words) {
    let ctx = '^^'
    for (const c of w) {
      add(ctx + c, 1)
      add(ctx[1] + c, 1)
      ctx = ctx[1] + c
    }
  }
  return m
}

function editDistance(a: string, b: string) {
  const d = Array.from({ length: a.length + 1 }, (_, i) => [i, ...Array(b.length).fill(0)])
  for (let j = 1; j <= b.length; j++) d[0][j] = j
  for (let i = 1; i <= a.length; i++) for (let j = 1; j <= b.length; j++) {
    d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1))
  }
  return d[a.length][b.length]
}

const clean = (w: string) => w.toLowerCase().replace(/[^a-z']/g, '')
const isWord = (w: string) => /^[a-z']+$/.test(w)
/** The text so far ends a sentence (or is empty), so the next word starts with a capital. */
const sentenceStart = (t: string) => /(^|[.?!]\s+)$/.test(t)

/** One press: which layer and key, the character it stands for, and whether it is a capital.
 * In the words layer `ch` is only kept once the word is spelled. */
type Entry = { layer: Layer; key: number; ch: string; cap: boolean }
/** Everything a knob click can change, so a double click can put it back. */
type State = { layer: Layer; token: Entry[]; sel: number; spelled: boolean; cursor: number; picked: boolean; punct: number | null; layerBar: number | null }

export default function TypingLab() {
  const [memory, setMemory] = createSignal<Memory>(loadMemory())
  const [layer, setLayer] = createSignal<Layer>('words')
  /** The word (or number, or signs) being typed, one entry per press. */
  const [token, setToken] = createSignal<Entry[]>([])
  /** Which suggestion is taken: 0 is the first guess while typing; -1 none. */
  const [sel, setSel] = createSignal(-1)
  /** The word's letters are fixed, not guessed as a word from its keys. */
  const [spelled, setSpelled] = createSignal(false)
  /** Exact layers: the caret, between characters (0 is before the first); the character before it is the one turning and Delete act on. */
  const [cursor, setCursor] = createSignal(0)
  /** The cursor character is picked: turning changes it instead of moving. */
  const [picked, setPicked] = createSignal(false)
  /** After Space twice: which punctuation mark ends the sentence. */
  const [punct, setPunct] = createSignal<number | null>(null)
  /** The layer bar is open on this layer. */
  const [layerBar, setLayerBar] = createSignal<number | null>(null)
  const [text, setText] = createSignal('')
  const [held, setHeld] = createSignal<string[]>([])
  const [chordSeen, setChordSeen] = createSignal<string | null>(null)
  const [language, setLanguage] = createSignal<Language>('English')
  const [phrase, setPhrase] = createSignal(0)
  const [startedAt, setStartedAt] = createSignal<number | null>(null)
  const [actions, setActions] = createSignal(0)
  const [results, setResults] = createSignal<{ wpm: number; accuracy: number; perChar: number }[]>([])
  /** The word just put in with Space, so Delete straight after can bring it back. */
  let undo: { text: string; state: State; learned: string; previous: string; form: string | null } | null = null
  let lastSpace = 0
  let repeat: number | undefined
  let spaceHold: number | undefined
  let entered = false
  let capitalHold: number | undefined
  let lastClick = 0
  let beforeClick: State | null = null
  let pressTurnAt = 0

  const exact = () => layer() !== 'words'

  /** Common words, the chosen language's first. */
  const base = createMemo(() => [...new Set(language() === 'Marathi' ? [...LISTS.Marathi, ...LISTS.English] : [...LISTS.English, ...LISTS.Marathi])])
  const baseRank = createMemo(() => new Map(base().map((w, i) => [w, i])))
  const dict = createMemo(() => [...new Set([...Object.keys(memory().counts), ...base()])])
  const known = (w: string) => baseRank().has(clean(w)) || clean(w) in memory().counts
  const model = createMemo(() => letterModel(dict()))
  const codes = createMemo(() => new Map(dict().map((w) => [w, codeOf(w)])))
  const byCode = createMemo(() => {
    const m = new Map<string, string[]>()
    for (const [w, k] of codes()) {
      if (!m.has(k)) m.set(k, [])
      m.get(k)!.push(w)
    }
    return m
  })

  /** The word before the caret, for guessing what comes next. */
  const previous = () => clean(text().trim().split(/\s+/).at(-1) ?? '')
  /** Likelier first: typed after the previous word, typed often, common. */
  const score = (w: string) => {
    const m = memory()
    const rank = baseRank().get(w)
    return (m.pairs[`${previous()} ${w}`] ?? 0) * 50 + (m.counts[w] ?? 0) * 10 + (rank === undefined ? 0 : 4 - Math.log10(rank + 1))
  }
  const byScore = (ws: string[]) => {
    const s = new Map(ws.map((w) => [w, score(w)]))
    return [...ws].sort((a, b) => s.get(b)! - s.get(a)! || a.length - b.length)
  }

  /** The letters of a key, likeliest first after `before`: letters that go on
   * to a word come first (common and often typed ones weigh more), then
   * letters that usually follow the two before. */
  const ranked = (key: number, before: string) => {
    const ctx = ('^^' + before).slice(-2)
    const m = model()
    const counts = memory().counts
    const rank = baseRank()
    const onward = dict().filter((w) => w.length > before.length && w.startsWith(before))
    // How much the words going on with each letter are used (about 1/rank).
    const goesOn = new Map<string, number>()
    for (const w of onward) {
      const r = rank.get(w)
      const c = w[before.length]
      goesOn.set(c, (goesOn.get(c) ?? 0) + (counts[w] ?? 0) * 5 + (r === undefined ? 0 : 100 / (r + 10)))
    }
    const follows = (c: string) => (m.get(ctx + c) ?? 0) * 4 + (m.get(ctx[1] + c) ?? 0)
    return [...LETTERS[key]].sort((a, b) => (goesOn.get(b) ?? 0) - (goesOn.get(a) ?? 0) || follows(b) - follows(a))
  }

  /** The characters as guessed one by one from the keys (or as spelled). */
  const literal = createMemo(() => {
    const t = token()
    if (spelled() || exact()) return t.map((e) => e.ch).join('')
    let s = ''
    for (const e of t) s += ranked(e.key, s)[0]
    return s
  })
  /** Whole words these keys could be. */
  const wholeWords = createMemo(() => {
    const t = token()
    return !t.length || spelled() || exact() ? [] : byScore(byCode().get(t.map((e) => e.key).join(',')) ?? [])
  })
  /** What Space takes when no other suggestion is picked. */
  const firstGuess = () => wholeWords()[0] ?? literal()

  /** The suggestion bar of the words layer. */
  const suggestions = createMemo(() => {
    if (exact()) return []
    const t = token()
    const m = memory()
    if (!t.length) {
      // After a space: the words you usually type next.
      const prev = previous()
      if (!prev) return []
      return byScore(Object.keys(m.pairs).filter((p) => p.startsWith(prev + ' ')).map((p) => p.slice(prev.length + 1))).slice(0, BAR)
    }
    // Longer words these keys (or the spelled letters) may start.
    const lit = literal()
    const code = t.map((e) => e.key).join(',') + ','
    const longer = isWord(lit) ? byScore(dict().filter((d) => d.length > t.length && (spelled() ? d.startsWith(lit) : codes().get(d)!.startsWith(code)))) : []
    return [...new Set([firstGuess(), ...wholeWords().slice(1, 3), lit, ...longer])].slice(0, BAR)
  })
  /** The token in small letters, as it would go in now. */
  const shownLower = () => (exact() ? literal() : (suggestions()[sel()] ?? (token().length ? firstGuess() : '')))
  /** Capitals: held keys, a name as learned, the start of a sentence. */
  const display = (w: string, caps: boolean[]) => {
    const form = !exact() && !caps.some(Boolean) ? memory().forms[w] : undefined
    let out = form ?? [...w].map((c, i) => (caps[i] ? c.toUpperCase() : c)).join('')
    if (out && sentenceStart(text())) out = out[0].toUpperCase() + out.slice(1)
    return out
  }
  const shown = () => display(shownLower(), token().map((e) => e.cap))
  /** The character before the caret in an exact layer. */
  const atChar = () => (exact() && cursor() > 0 ? token()[cursor() - 1] : null)

  const target = () => PRACTICE[language()][phrase() % PRACTICE[language()].length]

  function count() {
    if (startedAt() === null) setStartedAt(performance.now())
    setActions((a) => a + 1)
  }

  const save = (): State => ({ layer: layer(), token: token(), sel: sel(), spelled: spelled(), cursor: cursor(), picked: picked(), punct: punct(), layerBar: layerBar() })
  function restore(s: State) {
    setLayer(s.layer)
    setToken(s.token)
    setSel(s.sel)
    setSpelled(s.spelled)
    setCursor(s.cursor)
    setPicked(s.picked)
    setPunct(s.punct)
    setLayerBar(s.layerBar)
  }

  /** The token with every character filled in from what shows now. */
  function current(): Entry[] {
    const t = token()
    if (exact() || spelled()) return t
    const s = shownLower()
    const letters = s.length >= t.length ? s.slice(0, t.length) : literal()
    return t.map((e, i) => ({ ...e, ch: letters[i] }))
  }

  /** Words layer: a key adds a letter; returns where it went. */
  function pressWords(key: number) {
    // Spelled letters, or another suggestion picked, stay as they are.
    if (spelled() || sel() > 0) {
      const before = current()
      setToken([...before, { layer: 'words', key, ch: ranked(key, before.map((e) => e.ch).join(''))[0], cap: false }])
      setSpelled(true)
    } else setToken([...token(), { layer: 'words', key, ch: '', cap: false }])
    setSel(0)
    return token().length - 1
  }

  /** Exact layers: a key puts in its likeliest letter (or its first digit or
   * sign) at the caret, picked so that turning changes it. */
  function pressExact(key: number) {
    const t = token()
    const at = cursor()
    const l = layer()
    const ch = l === 'letters' ? ranked(key, t.slice(0, at).map((e) => e.ch).join(''))[0] : GROUPS[l][key][0]
    setToken([...t.slice(0, at), { layer: l, key, ch, cap: false }, ...t.slice(at)])
    setCursor(at + 1)
    setPicked(true)
    return at
  }

  /** The picked character steps through its key's group, either way round. */
  function stepChar(step: number) {
    const c = atChar()
    if (!c) return
    const g = [...GROUPS[c.layer][c.key]]
    const ch = g[(g.indexOf(c.ch) + step + g.length) % g.length]
    const at = cursor() - 1
    setToken(token().map((e, i) => (i === at ? { ...e, ch } : e)))
  }

  function moveCursor(step: number) {
    setCursor((c) => Math.min(Math.max(c + step, 0), token().length))
  }

  /** Moves the highlight along the suggestion bar (after a space, also to none). */
  function moveSuggestion(step: number) {
    const n = suggestions().length
    if (!n) return
    if (token().length) setSel((s) => (s + step + n) % n)
    else setSel((s) => ((s + 1 + step + n + 1) % (n + 1)) - 1)
  }

  /** Changes the punctuation mark Space twice put in. */
  function stepPunct(step: number) {
    const i = punct()
    if (i === null) return
    const n = (i + step + PUNCTUATION.length) % PUNCTUATION.length
    setText((t) => t.slice(0, -2) + PUNCTUATION[n] + ' ')
    setPunct(n)
  }

  /** Into another layer, keeping what is typed so far as it shows, capitals too. */
  function switchLayer(l: Layer) {
    let t = current()
    const form = exact() || t.some((e) => e.cap) ? undefined : memory().forms[t.map((e) => e.ch).join('')]
    if (form) t = t.map((e, i) => ({ ...e, cap: form[i] !== e.ch }))
    setToken(t)
    if (t.length) setSpelled(true)
    setLayer(l)
    setSel(0)
    setPicked(false)
    setCursor(t.length)
  }

  function chooseLayer() {
    const i = layerBar()
    setLayerBar(null)
    if (i !== null && LAYERS[i] !== layer()) switchLayer(LAYERS[i])
  }

  /** Counts a typed word, and the word before it (by -1 to take it back).
   * `form` is how it is written with capitals; null: in small letters. */
  function learn(c: string, prev: string, by: number, form?: string | null) {
    if (!c) return
    const m = memory()
    const bump = (r: Record<string, number>, k: string) => {
      const n = (r[k] ?? 0) + by
      const out = { ...r }
      if (n > 0) out[k] = n
      else delete out[k]
      return out
    }
    const counts = bump(m.counts, c)
    const forms = { ...m.forms }
    if (form) forms[c] = form
    if (form === null || !(c in counts)) delete forms[c]
    const next: Memory = { counts, pairs: prev ? bump(m.pairs, `${prev} ${c}`) : m.pairs, forms }
    setMemory(next)
    try {
      localStorage.setItem(STORE, JSON.stringify(next))
    } catch {
      // Learning just lasts this session.
    }
  }

  function forget() {
    const before = memory()
    setMemory(emptyMemory())
    remember(STORE, null)
    undoable('The lab forgot what it learned', () => {
      setMemory(before)
      remember(STORE, JSON.stringify(before))
    })
  }

  /** Puts the token in the text and goes back to words; returns the word learned, if any. */
  function commit() {
    const lower = shownLower()
    const out = shown()
    let learned = ''
    if (out) {
      if (isWord(lower) && (layer() === 'words' || layer() === 'letters')) {
        const caps = token().map((e) => e.cap)
        const form = [...lower].map((c, i) => (caps[i] ? c.toUpperCase() : c)).join('')
        // Capitals held in words add a form; letters are exact, so they set it or clear it.
        learn(lower, previous(), 1, form !== lower ? form : layer() === 'letters' ? null : undefined)
        learned = lower
      }
      setText((t) => t + out)
    }
    setToken([])
    setSel(-1)
    setSpelled(false)
    setLayer('words')
    setCursor(0)
    setPicked(false)
    return learned
  }

  function space() {
    const now = performance.now()
    if (layerBar() !== null) return chooseLayer()
    if (punct() !== null) {
      // Space again: the punctuation mark stays as it is.
      setPunct(null)
      lastSpace = 0
      return
    }
    if (!token().length && sel() < 0 && now - lastSpace < FULL_STOP_MS && /[^\s.,?!]\s$/.test(text())) {
      // Space twice: end the sentence; turning picks another mark.
      setText((t) => t.slice(0, -1) + '. ')
      setPunct(0)
      undo = null
      lastSpace = 0
      return
    }
    const before = { text: text(), state: save(), previous: previous(), form: memory().forms[shownLower()] ?? null }
    const learned = commit()
    setText((t) => t + ' ')
    undo = before.text !== text().slice(0, -1) || learned ? { ...before, learned } : null
    lastSpace = now
  }

  function del() {
    if (layerBar() !== null) {
      setLayerBar(null)
      return
    }
    setPunct(null)
    if (undo) {
      // Straight after Space: bring the token back as it was being typed.
      const u = undo
      undo = null
      if (u.learned) learn(u.learned, u.previous, -1, u.form)
      setText(u.text)
      restore(u.state)
      return
    }
    backspace()
  }

  function backspace() {
    if (exact()) {
      // The character before the caret, or before the token.
      const at = cursor() - 1
      if (at >= 0) {
        setToken(token().filter((_, i) => i !== at))
        setCursor(at)
        setPicked(false)
      } else setText((t) => t.slice(0, -1))
      return
    }
    const w = current()
    if (w.length) {
      setToken(w.slice(0, -1))
      setSel(w.length > 1 ? 0 : -1)
      if (w.length === 1) setSpelled(false)
    } else if (sel() >= 0) setSel(-1)
    else {
      const t = text()
      const tail = /[A-Za-z']+$/.exec(t)?.[0]
      if (tail) {
        // Back into a word: it is being typed again, with its suggestions.
        const before = t.slice(0, -tail.length)
        const starts = sentenceStart(before)
        const letters = [...tail.slice(0, -1)]
        setText(before)
        setToken(letters.map((c, i) => ({ layer: 'words', key: keyOf(c.toLowerCase()), ch: c.toLowerCase(), cap: c !== c.toLowerCase() && !(i === 0 && starts) })))
        setSpelled(letters.length > 0)
        setSel(letters.length ? 0 : -1)
      } else setText(t.slice(0, -1))
    }
  }

  /** Deletes the token, or the last word of the text. */
  function deleteWord() {
    if (token().length) {
      setToken([])
      setSel(-1)
      setSpelled(false)
      setCursor(0)
      setPicked(false)
    } else setText((t) => t.replace(/\S*\s*$/, ''))
  }

  function startDelete() {
    stopDelete()
    del()
    let n = 0
    const tick = () => {
      n += 1
      if (n <= WORDS_AFTER) backspace()
      else deleteWord()
      repeat = window.setTimeout(tick, n < WORDS_AFTER ? LETTER_REPEAT_MS : WORD_REPEAT_MS)
    }
    repeat = window.setTimeout(tick, REPEAT_AFTER_MS)
  }

  function stopDelete() {
    window.clearTimeout(repeat)
    repeat = undefined
  }

  function spaceDown() {
    entered = false
    window.clearTimeout(spaceHold)
    spaceHold = window.setTimeout(() => {
      // Held: Enter.
      entered = true
      finishPhrase()
    }, ENTER_HOLD_MS)
  }

  function spaceUp() {
    window.clearTimeout(spaceHold)
    if (entered) return
    count()
    space()
  }

  function letterDown(key: number) {
    if (layerBar() !== null) setLayerBar(null)
    setPunct(null)
    const l = layer()
    const at = l === 'words' ? pressWords(key) : pressExact(key)
    window.clearTimeout(capitalHold)
    if (l === 'words' || l === 'letters') {
      // Held: a capital.
      capitalHold = window.setTimeout(() => setToken((t) => t.map((e, i) => (i === at ? { ...e, cap: true } : e))), CAPITAL_HOLD_MS)
    }
  }

  function click() {
    const now = performance.now()
    if (now - pressTurnAt < CLICK_AFTER_TURN_MS) return
    if (beforeClick && now - lastClick < DOUBLE_CLICK_MS) {
      // Double click: undo the first click, open the layer bar.
      restore(beforeClick)
      beforeClick = null
      lastClick = 0
      setLayerBar(LAYERS.indexOf(layer()))
      return
    }
    beforeClick = save()
    lastClick = now
    if (layerBar() !== null) return chooseLayer()
    setPunct(null)
    if (layer() === 'words') {
      // The word as exact letters, the caret after its first.
      switchLayer('letters')
      setCursor(Math.min(1, token().length))
    } else if (atChar()) setPicked((x) => !x)
  }

  function turn(step: number) {
    if (layerBar() !== null) setLayerBar((i) => (i! + step + LAYERS.length) % LAYERS.length)
    else if (punct() !== null) stepPunct(step)
    else if (exact()) {
      if (picked()) stepChar(step)
      else moveCursor(step)
    } else moveSuggestion(step)
  }

  function finishPhrase() {
    commit()
    const typed = text().trim()
    const start = startedAt()
    if (start && typed) {
      const minutes = (performance.now() - start) / 60000
      const accuracy = 1 - editDistance(typed.toLowerCase(), target().toLowerCase()) / Math.max(target().length, 1)
      setResults((r) => [...r, { wpm: typed.length / 5 / minutes, accuracy: Math.max(0, accuracy), perChar: actions() / Math.max(typed.length, 1) }])
    }
    reset()
    setPhrase((p) => p + 1)
  }

  function onInput(m: { control: string; pressed: boolean; right?: boolean }) {
    // Which keys are down together (does the dial report chords?).
    if (!m.control.startsWith('knob')) {
      setHeld((h) => (m.pressed ? [...new Set([...h, m.control])] : h.filter((k) => k !== m.control)))
      if (m.pressed && held().length >= 2) setChordSeen(held().map((k) => NAMES[k]).join(' + '))
    }
    const letter = LETTER_KEYS.indexOf(m.control)
    if (!m.pressed) {
      if (m.control === DELETE) stopDelete()
      if (m.control === SPACE) spaceUp()
      if (letter >= 0) window.clearTimeout(capitalHold)
      return
    }
    if (m.control !== SPACE && m.control !== DELETE) undo = null
    if (letter >= 0) {
      count()
      letterDown(letter)
    } else if (m.control === SPACE) {
      spaceDown()
    } else if (m.control === DELETE) {
      count()
      startDelete()
    } else if (m.control === 'knob_turn') {
      count()
      turn(m.right ? 1 : -1)
    } else if (m.control === 'knob_press_turn') {
      // Not used: its release also reports a click.
      pressTurnAt = performance.now()
    } else if (m.control === 'knob_click') {
      count()
      click()
    }
  }

  const listening = onNightSky((m) => m.type === 'input' && onInput(m))
  onCleanup(() => {
    listening.then((off) => off())
    stopDelete()
    window.clearTimeout(spaceHold)
    window.clearTimeout(capitalHold)
  })

  const average = createMemo(() => {
    const r = results()
    if (!r.length) return null
    const mean = (f: (x: (typeof r)[number]) => number) => r.reduce((a, x) => a + f(x), 0) / r.length
    return { wpm: mean((x) => x.wpm), accuracy: mean((x) => x.accuracy), perChar: mean((x) => x.perChar) }
  })

  const keyLabel = (control: string) => {
    const i = LETTER_KEYS.indexOf(control)
    if (i >= 0) return GROUPS[layer()][i].toUpperCase()
    return control === SPACE ? 'Space' : control === DELETE ? 'Delete' : ''
  }
  const small = (control: string) => ({ 'font-size': keyLabel(control).length > 5 ? '12px' : '15px' })
  const on = (control: string) => held().includes(control)
  function reset() {
    setText('')
    setToken([])
    setSel(-1)
    setSpelled(false)
    setLayer('words')
    setCursor(0)
    setPicked(false)
    setPunct(null)
    setLayerBar(null)
    undo = null
    setStartedAt(null)
    setActions(0)
  }

  /** What the bar shows: the layer bar, punctuation, a character's group, the layer's keys, or words. */
  const bar = createMemo((): { cells: string[]; at: number; kind: string } => {
    if (layerBar() !== null) return { cells: LAYERS.map((l) => LAYER_NAMES[l]), at: layerBar()!, kind: 'layers' }
    if (punct() !== null) return { cells: PUNCTUATION, at: punct()!, kind: 'punct' }
    if (exact()) {
      const c = atChar()
      if (c) {
        const g = [...GROUPS[c.layer][c.key]]
        return { cells: g, at: g.indexOf(c.ch), kind: picked() ? 'picked' : 'group' }
      }
      return { cells: GROUPS[layer()], at: -1, kind: 'keys' }
    }
    return { cells: suggestions().map((w) => (known(w) ? display(w, []) : `“${w}”`)), at: sel(), kind: 'words' }
  })

  const hint = () => {
    if (layerBar() !== null) return 'Turn: choose a layer · click or Space: take it · Delete: never mind'
    if (punct() !== null) return 'Turn: . , ? ! · keep typing, or Space to keep it'
    if (exact()) {
      if (picked()) return 'Turn: change it · click: let go (then turning moves the cursor) · Space: take it'
      if (atChar()) return 'Turn: move · click: change this one · keys: add after it · Delete: remove it · Space: take it'
      return `${LAYER_NAMES[layer()]} until Space · keys: add · double click: other layers`
    }
    if (token().length) return 'Not the word? Click the knob to fix its letters · hold a key for a capital'
    return 'Space twice: . , ? ! · double click: 123, #+= · hold Space: Enter'
  }

  return (
    <>
      <p class="lead">
        Keys put things in, turning the knob chooses, a click switches, the thumbs take (Space) and remove (Delete). Words come out whole; a click turns the word into letters to spell or fix it; a double click opens 123 and #+=. Space twice ends a sentence, hold a letter for a capital, hold Space for Enter. It learns what you type here.
      </p>
      <p class="lab-apart"><Icon name="info" /><span>This is a practice space, separate from real typing. What it learns stays in this window. Type on the System wheel keeps its own words in typing.json, and nothing here changes them.</span></p>

      <div class="lab">
        <svg viewBox="0 0 420 300" class="lab-dial" role="img" aria-label="The dial's keys">
          <rect x="60" y="20" width="300" height="260" rx="60" class="lab-body" />
          <circle cx="210" cy="175" r="62" class="lab-knob" />
          <text x="210" y="160" class="lab-knob-t">knob</text>
          <text x="210" y="178" class="lab-knob-s">turn: choose</text>
          <text x="210" y="193" class="lab-knob-s">click: letters</text>
          <text x="210" y="208" class="lab-knob-s">twice: 123 #+=</text>
          <For each={[['top_left', 85], ['top_middle', 165], ['top_right', 245]] as [string, number][]}>
            {([c, x]) => (
              <g class={`lab-key${on(c) ? ' on' : ''}`}>
                <rect x={x} y="34" width="90" height="56" rx="14" />
                <text x={x + 45} y="67" style={small(c)}>{keyLabel(c)}</text>
              </g>
            )}
          </For>
          <For each={[['side_left_upper', 120], ['side_left_lower', 200]] as [string, number][]}>
            {([c, y]) => (
              <g class={`lab-key thumb${on(c) ? ' on' : ''}`}>
                <rect x="4" y={y} width="78" height="64" rx="14" />
                <text x="43" y={y + 37}>{keyLabel(c)}</text>
              </g>
            )}
          </For>
          <For each={[['side_right_upper', 120], ['side_right_lower', 200]] as [string, number][]}>
            {([c, y]) => (
              <g class={`lab-key${on(c) ? ' on' : ''}`}>
                <rect x="338" y={y} width="78" height="64" rx="14" />
                <text x="377" y={y + 37} style={small(c)}>{keyLabel(c)}</text>
              </g>
            )}
          </For>
        </svg>

        <div class="lab-type">
          <div class="lab-langs">
            <For each={['English', 'Marathi', 'Mixed'] as const}>
              {(l) => <button class={`lab-choice${language() === l ? ' sel' : ''}`} onClick={() => { setLanguage(l); setPhrase(0); reset() }}>{l}</button>}
            </For>
            <span class="lab-layer">{LAYER_NAMES[layer()]}</span>
          </div>
          <div class="lab-target">{target()}</div>
          <div class="lab-text">
            {text()}
            <Show when={exact()} fallback={<span class={`lab-word${known(shownLower()) ? '' : ' spelled'}`}>{shown()}</span>}>
              <span class="lab-word spelled">
                <Show when={cursor() === 0 && token().length}><span class="lab-caret" /></Show>
                <For each={[...shown()]}>
                  {(c, i) => (
                    <>
                      <span class={`lab-letter${i() === cursor() - 1 ? (picked() ? ' at picked' : ' at') : ''}`}>{c}</span>
                      <Show when={i() === cursor() - 1 && cursor() < token().length}><span class="lab-caret" /></Show>
                    </>
                  )}
                </For>
              </span>
            </Show>
            <Show when={!exact() || cursor() >= token().length}><span class="lab-caret" /></Show>
          </div>
          <div class={`lab-bar ${bar().kind}`} style={{ 'grid-template-columns': `repeat(${Math.max(bar().cells.length, 1)}, 1fr)` }}>
            <Show when={bar().cells.length} fallback={<span class="lab-sug muted">suggestions show here</span>}>
              <For each={bar().cells}>{(w, i) => <span class={`lab-sug${i() === bar().at ? ' sel' : ''}`}>{w}</span>}</For>
            </Show>
          </div>
          <div class="lab-choices"><span class="muted">{hint()}</span></div>
        </div>
      </div>

      <div class="rows" style={{ 'margin-top': '18px' }}>
        <div class="row">
          <div><div class="t">Your speed</div><div class="s">Hold Space at the end of each phrase: words a minute, how close it was, and dial actions per letter.</div></div>
          <div class="lab-stats">
            <Show when={average()} fallback={<span class="muted">type the phrase above</span>}>
              <b>{average()!.wpm.toFixed(1)}</b> wpm · <b>{(average()!.accuracy * 100).toFixed(0)}%</b> right · <b>{average()!.perChar.toFixed(2)}</b> actions a letter · {results().length} phrases
            </Show>
          </div>
        </div>
        <div class="row">
          <div><div class="t">Learned here</div><div class="s">Words you type come out whole next time and move up in the bar; names keep their capitals; words you type after one another are suggested after a space. Only in this lab.</div></div>
          <div class="lab-stats">
            {Object.keys(memory().counts).length} words · {Object.keys(memory().pairs).length} pairs
            <button class="btn quiet" style={{ 'margin-left': '10px' }} onClick={forget}>Forget</button>
          </div>
        </div>
        <div class="row">
          <div><div class="t">Two keys at once</div><div class="s">Press two keys together: if the dial reports both, chords can be a faster expert mode later.</div></div>
          <div class="lab-stats">{chordSeen() ? <span style={{ color: 'var(--nominal)' }}>seen: {chordSeen()}</span> : <span class="muted">not seen yet</span>}</div>
        </div>
      </div>
    </>
  )
}

const NAMES: Record<string, string> = {
  top_left: 'top left',
  top_middle: 'top middle',
  top_right: 'top right',
  side_left_upper: 'left upper',
  side_left_lower: 'left lower',
  side_right_upper: 'right upper',
  side_right_lower: 'right lower',
}
