use super::{Result, Shell};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
};

#[derive(Serialize, Deserialize)]
pub struct Menu {
    pub prompt: String,
    pub items: Vec<String>,
}

pub fn choose(args: &[String]) -> Result<()> {
    let prompt = match args {
        [] => "Choose an item".to_owned(),
        [flag, value] if matches!(flag.as_str(), "-p" | "--prompt") => value.clone(),
        _ => return Err("usage: rougarou dmenu [-p PROMPT]".into()),
    };
    let mut input = String::new();
    io::stdin().take(65537).read_to_string(&mut input)?;
    let menu = Menu {
        prompt,
        items: input.lines().map(str::to_owned).collect(),
    };
    let request = format!("dmenu {}", serde_json::to_string(&menu)?);
    if input.len() > 65536 || request.len() > 65536 || menu.items.is_empty() {
        return Err("menu requires at least one item and a request under 64 KiB".into());
    }
    let mut stream = UnixStream::connect(super::control::socket()?)?;
    stream.write_all(request.as_bytes())?;
    stream.shutdown(Shutdown::Write)?;
    let mut response = String::new();
    stream.take(32).read_to_string(&mut response)?;
    let index = response.parse::<usize>().map_err(|_| "menu cancelled")?;
    println!("{}", menu.items.get(index).ok_or("invalid selection")?);
    Ok(())
}

impl Shell {
    pub fn menu_request(&mut self, mut client: UnixStream, request: &str) {
        let Ok(menu) = serde_json::from_str::<Menu>(request) else {
            return;
        };
        if self.menu.is_some() || menu.items.is_empty() {
            let _ = client.write_all(b"cancel");
            return;
        }
        self.open("dmenu", "", None);
        if self.panel.is_some() {
            self.menu = Some((menu, client));
        }
    }
}
