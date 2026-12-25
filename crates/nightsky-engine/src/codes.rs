//! Finds the sign-in code in a message, or says there's none.
//!
//! A code is 4 to 8 characters, most often digits, near a word that says it
//! is one ("code", "OTP", "Bestätigungscode", "验证码"). What looks alike is
//! told apart: prices, dates, times, phone numbers, card endings, order and
//! room numbers, discount and error codes. In doubt there's none: a code that
//! isn't offered is still in its message, and a wrong one is only in the way.
//!
//! What's found is a secret. Nothing here keeps it or prints it.

/// How far a word may be from its code, in letters: one that can only mean a
/// sign-in, and one with other meanings.
const STRONG_REACH: usize = 60;
const WEAK_REACH: usize = 45;
/// What the end of a sentence and of a line count as.
const SENTENCE: usize = 20;
const LINE: usize = 8;

/// Words that mean a sign-in, whole.
const STRONG: &[&str] = &["otp", "2fa", "mfa", "passcode", "one-time", "onetime", "doğrulama", "vahvistuskoodi", "kertakoodi", "подтверждения", "підтвердження", "επαλήθευσης"];
/// And how such words begin.
const STRONG_STEMS: &[&str] = &["verif", "vérif", "authentic", "authentif", "autentic", "authentifi", "tvåfaktor", "einmal", "engångs", "engangs", "jednorázov", "jednorazow", "weryfikac", "ověřov", "верифик"];
/// Words with other meanings too, whole.
const WEAK: &[&str] = &[
    "code", "codes", "pin", "password", "passwort", "kennwort", "codice", "código", "codigo", "clave", "senha", "contraseña", "kod", "kodu", "kodunuz", "kodun", "kodem", "koden", "kode", "kodenn", "kód", "kódja", "kódod", "koodi", "koodisi", "cod", "codul", "код", "кода",
    "коды", "пароль", "κωδικός", "κωδικό", "κωδικος", "mã", "kodi",
];
/// How words made of two end: "Sicherheitscode", "säkerhetskod".
const WEAK_ENDS: &[&str] = &["code", "kod", "kode", "koodi", "koden", "kód"];
/// Of those, the ones that are something else.
const NOT_CODES: &[&str] = &["barcode", "postcode", "zipcode", "qrcode", "unicode", "decode", "encode", "xcode", "vscode", "promocode", "rabattcode", "gutscheincode", "aktionscode", "kortingscode", "strichcode", "opcode", "bytecode", "geocode", "streckkod", "rabattkod", "stregkode", "rabatkode", "alennuskoodi", "viivakoodi", "postkod"];
/// Scripts that don't part their words, or bend them: found anywhere.
const STRONG_ANYWHERE: &[&str] = &["验证码", "驗證碼", "校验码", "动态码", "認証コード", "確認コード", "認証番号", "ワンタイム", "인증번호", "인증 번호", "인증코드", "인증 코드", "ओटीपी", "सत्यापन", "رمز التحقق", "رمز التأكيد", "קוד אימות", "รหัส otp", "รหัสยืนยัน", "mã xác"];
const WEAK_ANYWHERE: &[&str] = &["コード", "코드", "कोड", "رمز", "كود", "קוד", "รหัส", "密码", "口令"];
/// What a "code" is about when it's no sign-in: the word before it or one of
/// the two after.
const OTHER_CODES: &[&str] = &[
    "promo", "promotional", "promotion", "promocional", "promotionnel", "postal", "postale", "post", "zip", "discount", "coupon", "gift", "voucher", "qr", "bar", "area", "error", "source", "status", "country", "exit", "dress", "vs", "studio", "claude", "review", "reviews", "barre", "barras",
    "descuento", "desconto", "sconto", "réduction", "reduction", "rabatt", "rabattu", "sort", "product", "tracking", "referral", "item", "snippet", "editor", "fiscale", "swift", "erro", "erreur", "errore", "fehler", "błędu", "pocztowy", "rabatowy", "indirim", "hata", "posta", "colour", "color",
];
/// Selling something: a plain "code" is a discount then.
const SELLING: &[&str] = &["off", "discount", "sale", "coupon", "voucher", "checkout", "save", "deal", "rabatt", "gutschein", "descuento", "desconto", "sconto", "soldes", "réduction", "promo", "korting", "indirim", "скидка", "скидку", "rabat", "rea"];
/// Programs talking of themselves.
const MACHINES: &[&str] = &["exited", "exit", "error", "exception", "crashed", "build", "pipeline", "commit", "merge", "compiled", "fehler", "erreur", "status"];
/// Words whose number, right after them, is something else; and how far that
/// number may be.
const OTHERS: &[(&str, usize)] = &[
    ("order", 16), ("orders", 16), ("invoice", 16), ("ticket", 16), ("booking", 16), ("reservation", 20), ("reference", 16), ("ref", 8), ("tracking", 18), ("parcel", 16), ("package", 16), ("shipment", 16), ("case", 12), ("bestellung", 18), ("bestellnummer", 10), ("rechnung", 18), ("sendung", 18),
    ("commande", 18), ("facture", 18), ("colis", 16), ("pedido", 18), ("factura", 18), ("fatura", 18), ("ordine", 18), ("fattura", 18), ("zamówienie", 18), ("заказ", 18), ("sipariş", 18), ("bestelling", 18), ("ordernummer", 10), ("customer", 14), ("kundennummer", 10), ("member", 14), ("policy", 16),
    ("room", 8), ("gate", 8), ("flight", 8), ("train", 8), ("bus", 8), ("seat", 8), ("raum", 8), ("zimmer", 8), ("salle", 8), ("sala", 8), ("version", 8), ("issue", 8), ("task", 8), ("pr", 6), ("id", 8), ("call", 20), ("phone", 16), ("tel", 8), ("telefon", 16), ("telephone", 16), ("téléphone", 16),
    ("teléfono", 16), ("hotline", 12), ("anrufen", 16), ("ending", 8), ("ends", 10), ("endet", 10), ("endend", 10), ("terminada", 10), ("terminant", 10), ("finissant", 10), ("card", 3), ("account", 3), ("karte", 3), ("konto", 3), ("carte", 3), ("compte", 3), ("tarjeta", 3), ("cuenta", 3), ("conto", 3),
    ("since", 3), ("until", 3), ("year", 3), ("in", 1),
];
/// Before or after an amount.
const MONEY: &[&str] = &["usd", "eur", "gbp", "inr", "rs", "kr", "zł", "chf", "pln", "sek", "nok", "dkk", "czk", "huf", "try", "tl", "aud", "cad", "jpy", "cny", "rub", "brl", "euro", "euros", "dollars", "pounds", "rupees", "руб"];
/// After a number that counts something.
const UNITS: &[&str] = &["min", "mins", "minute", "minutes", "minuten", "minuti", "minutos", "sec", "seconds", "hour", "hours", "days", "tage", "mb", "gb", "kb", "km", "kg", "mi", "miles", "points", "steps", "people", "items", "files", "messages", "photos", "am", "pm", "uhr", "views", "likes", "followers", "punkte"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Says {
    Strong,
    Weak,
}

/// A stretch of the message, by its letters' places.
#[derive(Clone, Copy)]
struct Span {
    from: usize,
    to: usize,
}

struct Number {
    span: Span,
    code: String,
    /// Letters among the digits.
    mixed: bool,
    lower: bool,
}

/// The sign-in code in a message of these lines (its title first), if it has one.
pub fn find<'a>(lines: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let text: Vec<char> = lines.into_iter().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n").chars().map(plain).take(1200).collect();
    let words = words(&text);
    let says = says(&text, &words);
    let strong = says.iter().any(|(_, s)| *s == Says::Strong);
    let has = |list: &[&str]| words.iter().any(|(_, w)| list.contains(&w.as_str()));
    if says.is_empty() || (!strong && (has(SELLING) || has(MACHINES))) {
        return None;
    }
    let numbers = numbers(&text);
    let mut best: Option<(usize, String)> = None;
    for n in &numbers {
        if other(&text, &words, &numbers, &says, n) {
            continue;
        }
        let near = says
            .iter()
            .filter_map(|(at, s)| {
                let away = distance(&text, *at, n.span);
                let reach = if *s == Says::Strong { STRONG_REACH } else { WEAK_REACH };
                let after = at.to <= n.span.from;
                // What could be a word or a year has to follow right behind.
                let year = n.code.len() == 4 && !n.mixed && (1900..2100).contains(&n.code.parse::<u32>().unwrap_or(0));
                let reach = if n.lower || year { if after { 5 } else { 0 } } else if n.mixed { reach.min(30) } else { reach };
                (away <= reach).then_some(away)
            })
            .min();
        // Six digits are what most codes have: a little nearer than they are.
        let Some(away) = near.map(|d| d + if n.code.len() == 6 { 0 } else { 6 }) else { continue };
        if best.as_ref().is_none_or(|(b, _)| away < *b) {
            best = Some((away, n.code.clone()));
        }
    }
    best.map(|(_, code)| code)
}

/// Digits of other scripts and wide ones as ASCII, and every blank a space.
fn plain(c: char) -> char {
    let from = |zero: u32| char::from_digit((c as u32) - zero, 10).unwrap_or(c);
    match c {
        '\u{FF10}'..='\u{FF19}' => from(0xFF10),
        '\u{0660}'..='\u{0669}' => from(0x0660),
        '\u{06F0}'..='\u{06F9}' => from(0x06F0),
        '\u{0966}'..='\u{096F}' => from(0x0966),
        '\n' => '\n',
        '\u{2010}'..='\u{2015}' => '-',
        '：' => ':',
        c if c.is_whitespace() => ' ',
        c => c,
    }
}

/// The words, lowercase, with "one-time" as one.
fn words(text: &[char]) -> Vec<(Span, String)> {
    let mut out: Vec<(Span, String)> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if !text[at].is_alphanumeric() {
            at += 1;
            continue;
        }
        let from = at;
        while at < text.len() && text[at].is_alphanumeric() {
            at += 1;
        }
        let raw: String = text[from..at].iter().collect();
        // The banks' TAN, and not the word for "so".
        let word = if raw == "TAN" || raw == "mTAN" { "otp".into() } else { raw.to_lowercase() };
        match out.last_mut() {
            Some((s, w)) if w == "one" && matches!(word.as_str(), "time") && from == s.to + 1 => {
                s.to = at;
                *w = "one-time".into();
            }
            _ => out.push((Span { from, to: at }, word)),
        }
    }
    out
}

/// Where the message says there's a code.
fn says(text: &[char], words: &[(Span, String)]) -> Vec<(Span, Says)> {
    let mut out = Vec::new();
    for (i, (span, word)) in words.iter().enumerate() {
        let w = word.as_str();
        if STRONG.contains(&w) || STRONG_STEMS.iter().any(|s| w.starts_with(s)) {
            out.push((*span, Says::Strong));
        } else if (WEAK.contains(&w) || WEAK_ENDS.iter().any(|e| w.ends_with(e))) && !NOT_CODES.contains(&w) {
            let about = |at: Option<usize>| at.and_then(|at| words.get(at)).is_some_and(|(_, w)| OTHER_CODES.contains(&w.as_str()));
            if !about(i.checked_sub(1)) && !about(Some(i + 1)) && !about(Some(i + 2)) {
                out.push((*span, Says::Weak));
            }
        }
    }
    let low: Vec<char> = text.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    for (list, says) in [(STRONG_ANYWHERE, Says::Strong), (WEAK_ANYWHERE, Says::Weak)] {
        for word in list {
            let word: Vec<char> = word.chars().collect();
            out.extend(low.windows(word.len()).enumerate().filter(|(_, w)| *w == word).map(|(from, _)| (Span { from, to: from + word.len() }, says)));
        }
    }
    out
}

/// What could be a code by its shape alone.
fn numbers(text: &[char]) -> Vec<Number> {
    // Runs of plain letters and digits; a letter of another script ends one.
    let mut runs: Vec<Span> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if !text[at].is_ascii_alphanumeric() {
            at += 1;
            continue;
        }
        let from = at;
        while at < text.len() && text[at].is_ascii_alphanumeric() {
            at += 1;
        }
        runs.push(Span { from, to: at });
    }
    let digits = |s: &Span| text[s.from..s.to].iter().all(char::is_ascii_digit);
    let between = |i: usize| (runs[i + 1].from == runs[i].to + 1).then(|| text[runs[i].to]);
    let mut out = Vec::new();
    let mut i = 0;
    while i < runs.len() {
        if !digits(&runs[i]) {
            out.extend(mixed(text, runs[i]));
            i += 1;
            continue;
        }
        // Digits parted by one sign each belong together: a phone number, a
        // date, an amount, or a code written in two halves.
        let first = i;
        while i + 1 < runs.len() && digits(&runs[i + 1]) && between(i).is_some_and(|c| " -.,:/'".contains(c)) {
            i += 1;
        }
        let group = &runs[first..=i];
        i += 1;
        let before = group[0].from.checked_sub(1).map(|b| text[b]);
        let after = text.get(group[group.len() - 1].to).copied();
        let parted: Vec<char> = (first..first + group.len() - 1).filter_map(between).collect();
        let len = |s: &Span| s.to - s.from;
        if before.is_some_and(|c| "+(*•#/@_=.…$€£¥₹₽₩~".contains(c)) && !(before == Some('#') && web_otp(text, group[0].from)) {
            continue;
        }
        if after.is_some_and(|c| "%$€£¥₹₽₩°/@_=)-".contains(c)) {
            continue;
        }
        // "G-123456": the digits are the code. "INV-123456" is no code.
        if before == Some('-') {
            let letters = text[..group[0].from - 1].iter().rev().take_while(|c| c.is_alphanumeric()).count();
            if letters > 2 || letters == 0 {
                continue;
            }
        }
        let mut give = |span: Span| {
            let code: String = text[span.from..span.to].iter().filter(|c| c.is_ascii_digit()).collect();
            if (4..=8).contains(&code.len()) {
                out.push(Number { span, code, mixed: false, lower: false });
            }
        };
        match group {
            [one] => give(*one),
            [a, b] if len(a) == len(b) && (2..=4).contains(&len(a)) && (parted[0] == ' ' || (parted[0] == '-' && len(a) > 2)) => give(Span { from: a.from, to: b.to }),
            _ if parted.iter().all(|c| *c == ' ') => {
                // Short groups in a row are a phone or a card number.
                if group.iter().all(|s| len(s) <= 4) && group.iter().map(len).sum::<usize>() >= 7 {
                    continue;
                }
                group.iter().for_each(|s| give(*s));
            }
            _ => {}
        }
    }
    out
}

/// "@bank.example #123456": the line phones read codes from by themselves.
fn web_otp(text: &[char], from: usize) -> bool {
    let line = text[..from].iter().rposition(|c| *c == '\n').map_or(0, |n| n + 1);
    text.get(line) == Some(&'@')
}

/// A code with letters in it: "5KF7Q".
fn mixed(text: &[char], s: Span) -> Option<Number> {
    let code = &text[s.from..s.to];
    let (upper, lower) = (code.iter().any(char::is_ascii_uppercase), code.iter().any(char::is_ascii_lowercase));
    let digits = code.iter().filter(|c| c.is_ascii_digit()).count();
    let beside = |c: Option<&char>| c.is_some_and(|c| "-/@_=.#:'".contains(*c) || c.is_alphanumeric());
    let whole = !beside(s.from.checked_sub(1).and_then(|b| text.get(b)).filter(|c| !":#".contains(**c))) && !beside(text.get(s.to).filter(|c| !".:'".contains(**c)));
    ((5..=8).contains(&code.len()) && digits > 0 && !(upper && lower) && whole).then(|| Number { span: s, code: code.iter().collect(), mixed: true, lower })
}

/// How far apart a word and a number are, ends of sentences and lines counted in.
fn distance(text: &[char], a: Span, b: Span) -> usize {
    let (from, to) = if a.to <= b.from { (a.to, b.from) } else { (b.to.min(a.from), a.from) };
    let gap = &text[from..to];
    let ends = gap.windows(2).filter(|w| ".!?".contains(w[0]) && w[1].is_whitespace()).count() + gap.iter().filter(|c| "。！？".contains(**c)).count();
    gap.len() + ends * SENTENCE + gap.iter().filter(|c| **c == '\n').count() * LINE
}

/// Whether the words beside a number say it's something else.
fn other(text: &[char], words: &[(Span, String)], numbers: &[Number], says: &[(Span, Says)], n: &Number) -> bool {
    let before = words.iter().rposition(|(s, _)| s.to <= n.span.from);
    let after = words.iter().find(|(s, _)| s.from >= n.span.to);
    let beside = |s: Span| distance(text, s, n.span) <= 2;
    let is = |w: Option<&(Span, String)>, list: &[&str]| w.is_some_and(|(s, w)| beside(*s) && list.contains(&w.as_str()));
    if is(before.map(|i| &words[i]), MONEY) || is(after, MONEY) || is(after, UNITS) {
        return true;
    }
    // "order number 48291": the nearest such word before it, with neither a
    // word for a code nor another number in between.
    let Some(last) = before else { return false };
    for (s, w) in words[..=last].iter().rev() {
        let away = distance(text, *s, n.span);
        if away > 20 || says.iter().any(|(a, _)| a.from <= s.from && a.to >= s.to) || numbers.iter().any(|o| o.span.from <= s.from && o.span.to >= s.to) {
            return false;
        }
        if OTHERS.iter().any(|(o, reach)| o == w && away <= *reach) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages with a code, all made up.
    const CODES: &[(&str, &str, &str)] = &[
        ("Example Bank", "Your verification code is 482910. It expires in 10 minutes.", "482910"),
        ("", "482910 is your Example verification code.", "482910"),
        ("Verification code", "482910", "482910"),
        ("Example", "G-482910 is your Example verification code.", "482910"),
        ("Example", "Use 4821 as your OTP to log in. Do not share it with anyone.", "4821"),
        ("Example", "Your code: 482 910", "482910"),
        ("Example", "Your code is 482-910. Don't share it.", "482910"),
        ("Example", "Security code: 48291034", "48291034"),
        ("Example Games", "Your Example Guard code is 5KF7Q", "5KF7Q"),
        ("Example", "Login code: 48291. Do not give this code to anyone, even if they say they are from Example!", "48291"),
        ("Example", "One-time password: 482910 for the payment of $1,299.00 to Shop 7741", "482910"),
        ("Example", "Your OTP for the payment of INR 4999 at SHOP is 482910. Valid for 5 minutes.", "482910"),
        ("Example", "482910 is your one time PIN. If you did not ask for it, call 0800 123456.", "482910"),
        ("Example", "Your code for order 88123 is 482910", "482910"),
        ("Example", "Use 482910 to verify your identity.", "482910"),
        ("Example", "Your 2FA token is 482910", "482910"),
        ("Example", "Code 2026 confirms your sign-in", "2026"),
        ("Example", "482910 is your code.\n@example.com #482910", "482910"),
        ("Beispielbank", "Ihr Bestätigungscode lautet 482910. Gültig bis 23.12.2026, 18:30 Uhr.", "482910"),
        ("Beispielbank", "TAN 482910 für die Überweisung von 1.250,00 EUR auf Konto DE12.", "482910"),
        ("Beispiel", "Dein Sicherheitscode: 4829", "4829"),
        ("Exemple", "Votre code de vérification est 482910. Ne le partagez pas.", "482910"),
        ("Exemple", "482910 est votre code de connexion Exemple", "482910"),
        ("Ejemplo", "Tu código de verificación es 482910", "482910"),
        ("Ejemplo", "Clave: 48291. No la compartas.", "48291"),
        ("Exemplo", "Seu código de acesso é 482910", "482910"),
        ("Esempio", "Il tuo codice di sicurezza è 482910", "482910"),
        ("Voorbeeld", "Je verificatiecode is 482910", "482910"),
        ("Przykład", "Twój kod weryfikacyjny to 482910", "482910"),
        ("Exempel", "Din säkerhetskod är 482910", "482910"),
        ("Esimerkki", "Vahvistuskoodisi on 482910. Koodi: 482910", "482910"),
        ("Örnek", "Doğrulama kodunuz: 482910", "482910"),
        ("Příklad", "Váš ověřovací kód je 482910", "482910"),
        ("Пример", "Ваш код подтверждения: 482910. Никому его не сообщайте.", "482910"),
        ("Παράδειγμα", "Ο κωδικός επαλήθευσης είναι 482910", "482910"),
        ("示例", "【示例】您的验证码是482910，5分钟内有效。", "482910"),
        ("範例", "您的驗證碼為 482910，請勿告訴他人", "482910"),
        ("例", "認証コード：482910　有効期限は10分です", "482910"),
        ("例", "４８２９１０ がワンタイムパスワードです", "482910"),
        ("예시", "[예시] 인증번호 [482910]를 입력해 주세요", "482910"),
        ("مثال", "رمز التحقق الخاص بك هو ٤٨٢٩١٠", "482910"),
        ("דוגמה", "קוד אימות: 482910", "482910"),
        ("उदाहरण", "आपका ओटीपी 482910 है", "482910"),
        ("ตัวอย่าง", "รหัส OTP ของคุณคือ 482910", "482910"),
        ("Ví dụ", "Mã xác nhận của bạn là 482910", "482910"),
        ("Contoh", "Kode verifikasi Anda 482910", "482910"),
        ("Exemplu", "Codul tău este 482910", "482910"),
    ];

    /// Messages with none.
    const NONE: &[(&str, &str)] = &[
        ("Shop", "Your order 48291034 has shipped"),
        ("Shop", "Order #482910 is on its way. Track it in the app."),
        ("Shop", "Order number: 482910. Your pickup code will follow by email."),
        ("Shop", "Use code SAVE20 for 20% off until 24 December"),
        ("Shop", "Use promo code 482910 at checkout"),
        ("Shop", "Your discount code: XMAS26"),
        ("Shop", "Your total is $4829.10. Thank you!"),
        ("Bank", "You spent 4829 INR with the card ending 4829"),
        ("Bank", "Your PIN was changed. Card ending in 4829."),
        ("Bank", "Never share your code. Questions? Call 0800 482910"),
        ("Bank", "We never ask for your code. Call +1 555 482 9103."),
        ("Bank", "Your password was changed on 23.12.2026 at 18:30"),
        ("Bank", "Your password was changed on 2026-12-23"),
        ("Alex", "Call me on 555-4829"),
        ("Alex", "My number is 0151 4829 1034, the door code comes later"),
        ("Alex", "See you in 2027!"),
        ("Alex", "Did you see the 1984 code of conduct?"),
        ("Alex", "482910"),
        ("Alex", "The zip code is 48291"),
        ("Alex", "Our postcode: 48291"),
        ("Build", "Process exited with code 1603"),
        ("Installer", "Error code 80070005"),
        ("Installer", "Setup failed, error code: 482910"),
        ("Visual Studio Code", "Task 4829 finished"),
        ("VS Code", "Restart to update to 1.107.0"),
        ("Reviews", "Code review: 4829 lines changed"),
        ("Travel", "Flight 4829 now boards at gate 12. Your booking code is in the app."),
        ("Hotel", "Room 4829 is ready. The door code is in the app."),
        ("Travel", "Your booking reference is 482910"),
        ("Fitness", "You walked 4829 steps today"),
        ("Mail", "12345678 unread messages"),
        ("Video", "Your video about QR codes has 48291 views"),
        ("Meeting", "Meeting ID: 482910"),
        ("Laden", "Ihre Bestellung 48291034 wurde versandt"),
        ("Laden", "Mit dem Gutscheincode 482910 sparen"),
        ("Boutique", "Votre commande 482910 est prête"),
        ("Boutique", "Code promo 482910 : -20 %"),
        ("Tienda", "Tu pedido 482910 ha salido"),
        ("Tienda", "Código postal 48291"),
        ("Sklep", "Kod rabatowy 482910"),
        ("Магазин", "Ваш заказ 482910 готов"),
        ("商店", "您的订单 48291034 已发货"),
        ("Clock", "Alarm 07:30"),
        ("Example", "Open https://example.com/verify/482910 to verify your address"),
        ("Example", "Your verification code will arrive within 10 minutes"),
        ("Example", "Your code is 123"),
        ("Example", "Your code is 123456789"),
        ("", ""),
    ];

    #[test]
    fn finds_the_code_in_messages_of_many_languages() {
        let wrong: Vec<_> = CODES.iter().filter_map(|(title, text, code)| Some((*text, find([*title, *text]))).filter(|(_, got)| got.as_deref() != Some(*code))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn finds_none_where_there_is_none() {
        let wrong: Vec<_> = NONE.iter().filter_map(|(title, text)| find([*title, *text]).map(|got| (*text, got))).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn any_text_at_all_is_fine() {
        for text in ["-", "code", "code -", "#", "+", "code 4-", "4-4", "\u{0}1234", "code \u{1F600}482910\u{1F600}", "@", "@\n#1234"] {
            let _ = find([text]);
        }
        assert_eq!(find(["code \u{1F600}482910\u{1F600}"]).as_deref(), Some("482910"));
        let long = "code 1 ".repeat(5000);
        let began = std::time::Instant::now();
        assert_eq!(find([long.as_str()]), None);
        assert!(began.elapsed().as_millis() < 500, "a long message is only looked at so far");
    }
}
