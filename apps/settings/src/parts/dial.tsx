// The dial's own page: whether you use one, and what each control does.
import { Toggle } from '../components/ui'
import { change, get } from '../store'
import { DialMap } from './dial-map'
import TypingLab from './TypingLab'

export const UseDial = () => <Toggle on={!!get('controls.dial')} onChange={(v) => void change('controls.dial', v)} />
export const DialKeys = DialMap
export const Typing = TypingLab
