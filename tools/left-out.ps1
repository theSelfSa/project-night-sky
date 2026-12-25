# Words typing never offers as a suggestion, shared by wordlist.ps1 and
# namelist.ps1 (dot-sourced). They can still be typed letter by letter, and
# once typed they're learned like any other word.

$blocked = @(
    'anal', 'anus', 'arse', 'arsehole', 'ass', 'asshole', 'bastard', 'bitch', 'bitches', 'blowjob',
    'bollocks', 'boob', 'boobs', 'bullshit', 'butt', 'clit', 'cock', 'cocks', 'crap', 'cum',
    'cunt', 'damn', 'dick', 'dicks', 'dildo', 'dyke', 'erotic', 'fag', 'faggot', 'fags',
    'fuck', 'fucked', 'fucker', 'fucking', 'fucks', 'goddamn', 'hentai', 'horny', 'jizz', 'milf',
    'motherfucker', 'nazi', 'nigga', 'nigger', 'niggers', 'nipple', 'nipples', 'nude', 'nudes', 'nudity',
    'orgasm', 'penis', 'piss', 'porn', 'porno', 'pornography', 'prick', 'pussy', 'rape', 'raped',
    'retard', 'retarded', 'sex', 'sexy', 'shit', 'shits', 'shitty', 'slut', 'sluts', 'tit',
    'tits', 'tranny', 'twat', 'vagina', 'wank', 'wanker', 'whore', 'whores', 'xxx'
)
# Words books still print but people don't type: old English, mostly from
# scripture and older books, and what scanning and citing leave behind. Left
# out like the words above, because on shared keys they show beside a word
# people do use (typing "we" offered "ye", "shy" offered "thy", "held" "ibid").
# Formal words still in use (upon, thus, shall, whom, hence) stay.
$bookish = @(
    'betwixt', 'brethren', 'canst', 'couldst', 'didst', 'doth', 'dost', 'ere', 'forsooth', 'hadst',
    'hast', 'hath', 'hither', 'lo', 'methinks', 'morrow', 'nay', 'oft', 'prithee', 'saith',
    'shalt', 'shouldst', 'thee', 'thence', 'thine', 'thither', 'thou', 'thy', "'tis", 'tis',
    "'twas", 'twas', 'unto', 'verily', 'wast', 'whence', 'wherefore', 'whither', 'wouldst', 'yea',
    'ye',
    # Scanning and citing: "ibid." in footnotes, "ofthe" for "of the", bbe.
    'bbe', 'ibid', 'ofthe'
)
$leftOut = [Collections.Generic.HashSet[string]]::new([string[]]($blocked + $bookish))
