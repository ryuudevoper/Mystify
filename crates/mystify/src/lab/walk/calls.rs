//! Everyone in a call has their own switch and amount.
use super::*;
use duck::{call::{Call, Someone, Status, View}, Preferences};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MYSTIFY_FIXTURE and a GPU"]
async fn everyone_in_a_call_can_be_set() {
    let mut w = Walk::playing(NORMAL).await;
    i18n::set(i18n::Language::Portuguese);
    let someone = |id: &str, name: &str, talks| Someone { id: id.into(), name: name.into(), talks };
    let people = vec![someone("1", "Ana", true), someone("2", "Caio", false), someone("3", "Um nome bem comprido que quase não cabe na linha", false)];
    w.desk().extra.duck = Preferences { on: true, ..Default::default() };
    w.desk().v.call = Some(Call::pretend(View { status: Status::InCall, people, deaf: false }));
    w.desk().v.settings_tab = settings::SettingsTab::Audio;
    w.go(Route::Settings).await;
    let lower = tr("Lower the music when someone talks");
    w.scroll_to(lower, 200.).await;
    w.click(&format!("Caio: {lower}"));
    w.wait().await;
    let d = &w.desk().extra.duck;
    assert!(d.keeps("2").is_none() && d.keeps("1").is_some() && d.people["2"].name == "Caio");
    w.save("calls-1");
    w.click(tr("Only for the people I choose"));
    w.wait().await;
    let d = &w.desk().extra.duck;
    assert!(d.keeps("1").is_none() && d.keeps("2").is_none());
    w.click(&format!("Ana: {lower}"));
    w.wait().await;
    assert_eq!(w.desk().extra.duck.keeps("1"), Some(0.35));
    w.save("calls-2");
    w.desk().v.call = Some(Call::pretend(View { status: Status::Unlinked, ..Default::default() }));
    w.wait().await;
    w.save("calls-3");
}
