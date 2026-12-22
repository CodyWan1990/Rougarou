use super::*;
use ui::Action;

const ACTIONS: &[(&str,&str)] = &[("logout","Log out"),("suspend","Suspend"),("reboot","Restart"),("shutdown","Shut down")];

pub fn actions(direct:bool) -> Vec<(String,Action)> {
    ACTIONS.iter().filter(|(id,_)|direct || *id=="logout")
        .map(|&(id,label)|(label.into(),Action::Session(id))).collect()
}

impl Shell {
    pub fn confirm_session(&mut self, name:&str) -> Result<()> {
        let Some(&(id,label)) = ACTIONS.iter().find(|(id,_)|*id==name) else {
            return Err("Session action unavailable".into());
        };
        if !self.status.direct && id!="logout" {return Err("Host power actions are disabled in nested sessions".into());}
        self.open("confirm-session","",None);
        self.status.context=vec![
            ("Cancel".into(),Action::Close),
            (format!("Confirm · {label}"),Action::Confirm(id)),
        ];
        Ok(())
    }

    pub fn finish_session(&mut self,id:&str) {
        if self.panel.as_deref()!=Some("confirm-session") {return}
        self.close();
        if id=="logout" {
            if self.status.direct { self.control.action(json!({"cmd":"quit"})); } else { self.logout=true; }
            return;
        }
        if !self.status.direct { return; }
        let verb = match id { "shutdown"=>"poweroff", "reboot"=>"reboot", "suspend"=>"suspend", _=>return };
        match std::process::Command::new("systemctl").arg(verb).spawn() {
            Ok(mut child) => { std::thread::spawn(move || {let _=child.wait();}); }
            Err(e) => self.notify("Session".into(),e.to_string()),
        }
    }
}

#[test]
fn nested_session_hides_host_power_actions() {
    assert_eq!(actions(true).len(),4);
    assert!(matches!(actions(false).as_slice(),[(_,Action::Session("logout"))]));
}
