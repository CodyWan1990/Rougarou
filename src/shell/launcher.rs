use super::*;
use ui::Action;
use std::sync::OnceLock;

struct Expression<'a>(&'a [u8]);

impl Expression<'_> {
    fn space(&mut self) {
        while self.0.first().is_some_and(u8::is_ascii_whitespace) { self.0 = &self.0[1..]; }
    }

    fn parse(&mut self, minimum: u8, depth: usize) -> Option<f64> {
        if depth > 32 { return None; }
        self.space();
        let mut left = match *self.0.first()? {
            b'(' => {
                self.0 = &self.0[1..];
                let inner = self.parse(0,depth+1)?;
                self.0 = self.0.strip_prefix(b")")?;
                inner
            }
            sign @ (b'-'|b'+') => {
                self.0 = &self.0[1..];
                self.parse(3,depth+1)? * if sign == b'-' { -1. } else { 1. }
            }
            _ => {
                let len = self.0.iter().take_while(|b| b.is_ascii_digit() || **b == b'.').count();
                let value = std::str::from_utf8(&self.0[..len]).ok()?.parse::<f64>().ok()?;
                self.0 = &self.0[len..];
                value
            }
        };
        loop {
            self.space();
            let Some(&op) = self.0.first() else { break };
            let power = match op { b'+'|b'-' => 1, b'*'|b'/'|b'%' => 2, b'^' => 3, _ => break };
            if power < minimum { break; }
            self.0 = &self.0[1..];
            let right = self.parse(power + u8::from(op != b'^'),depth+1)?;
            left = match op {
                b'+' => left+right, b'-' => left-right, b'*' => left*right,
                b'/' => left/right, b'%' => left%right, _ => left.powf(right),
            };
        }
        left.is_finite().then_some(left)
    }
}

fn calculate(text: &str) -> Option<String> {
    let mut expr = Expression(text.as_bytes());
    let answer = expr.parse(0,0)?;
    expr.0.is_empty().then(|| answer.to_string())
}

fn score(text: &str, query: &str) -> Option<usize> {
    let text = text.to_lowercase();
    if text == query { return Some(0); }
    if let Some(index) = text.find(query) { return Some(1+index); }
    let mut rest = text.as_str();
    let mut skipped = 0;
    for ch in query.chars() {
        let i = rest.find(ch)?;
        skipped += i;
        rest = &rest[i+ch.len_utf8()..];
    }
    Some(1000+skipped)
}

#[derive(serde::Deserialize)]
struct Emoji { emoji: String, name: String, keywords: Vec<String>, category: String }

pub fn results(query: &str, apps: &[App], state: &Value, status: &Status) -> Vec<(String, Action)> {
    let q = query.trim();
    let (provider, arg) = q.split_once(' ').unwrap_or((q, ""));
    let arg = arg.trim();
    match provider {
        "/pinned" => return status.pins.iter().filter_map(|id|App::find(apps,id)).filter(|&i|score(&apps[i].name,arg).is_some())
            .map(|i|(apps[i].name.clone(),Action::Launch(i))).collect(),
        "/session" => return super::session::actions(status.direct).into_iter().filter(|(name,_)|name.to_lowercase().contains(arg)).collect(),
        "/win" => return ui::rows("windows",arg,&[],state,None,status).into_iter()
            .filter(|(name,_)| name.to_lowercase().contains(arg)).collect(),
        "/wall" => return ui::browser_rows("wallpapers",arg,&status.browser),
        "/emo" => {
            static EMOJI: OnceLock<Vec<Emoji>> = OnceLock::new();
            let all = EMOJI.get_or_init(|| serde_json::from_slice(include_bytes!("../../assets/shell/emoji.json")).unwrap_or_default());
            return all.iter().filter(|e| e.name.contains(arg) || e.emoji == arg || e.category.contains(arg)
                || e.keywords.iter().any(|word| word.contains(arg)))
                .map(|e| (format!("{}    {}",e.emoji,e.name),Action::Copy(e.emoji.clone()))).collect();
        }
        "/settings" => return ui::rows("settings",arg,&[],state,None,status),
        _ => {}
    }
    let mut rows = vec![];
    let explicit = provider == "/calc" || q.starts_with('=');
    let math = if provider == "/calc" { arg } else { q.trim_start_matches('=') };
    if (explicit || math.contains(['+', '-', '*', '/', '%', '^'])) && let Some(answer) = calculate(math) {
        rows.push((format!("= {answer}    ·    Copy result"),Action::Copy(answer)));
    }
    if explicit { return rows; }
    let mut matches = apps.iter().enumerate().filter_map(|(i,a)| {
        let rank = if q.is_empty() { 0 } else {
            score(&a.name,q).into_iter().chain(score(&a.id,q)).min()?
        };
        Some((rank,i))
    }).collect::<Vec<_>>();
    matches.sort_unstable();
    rows.extend(matches.into_iter().map(|(_,i)| (apps[i].name.clone(),Action::Launch(i))));
    rows
}

#[test]
fn providers_copy_math_and_emoji_without_interpreting_commands() {
    assert_eq!(calculate(" 4 * (2 + 3) - 2^3^2"), Some("-492".into()));
    for input in ["1/0","1+2x","(3+","exec(1)","4 4","2^9999"] { assert_eq!(calculate(input), None); }
    let result = results("/emo smile",&[],&Value::Null,&Status::default());
    assert!(result.iter().any(|(_,a)| matches!(a,Action::Copy(s) if s == "😀")));
    let apps = [App::fixture("File Manager"),App::fixture("fm")];
    let rows = results("fm",&apps,&Value::Null,&Status::default());
    assert!(matches!(rows.as_slice(), [(_,Action::Launch(1)),(_,Action::Launch(0))]));
}
