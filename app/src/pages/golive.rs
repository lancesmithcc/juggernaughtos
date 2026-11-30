//! Go live: where each website is sent when it's published. Sites are built and
//! previewed here; connect the owner's server over SSH (Juggernaught's key or a
//! password) or a GitHub repository, name the platform, and leave notes so the
//! agent builds something that works there.
use crate::api::{create_site, go_live, go_live_forget_server_key, go_live_hosting, go_live_test_server, GoLiveView, HostingInput};
use leptos::prelude::*;

fn clean(e: ServerFnError) -> String {
    e.to_string().replace("error running server function: ", "")
}

type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = Result<GoLiveView, ServerFnError>>>>;

#[derive(Clone, Copy)]
struct Ctx {
    site: RwSignal<Option<String>>,
    busy: RwSignal<Option<&'static str>>,
    msg: RwSignal<Option<String>>,
    ok: RwSignal<Option<String>>,
    form: RwSignal<HostingInput>,
    state: RwSignal<Option<GoLiveView>>,
}

impl Ctx {
    fn run(self, label: &'static str, fut: Fut) {
        self.busy.set(Some(label));
        self.msg.set(None);
        self.ok.set(None);
        leptos::task::spawn_local(async move {
            match fut.await {
                Ok(v) => self.take(v),
                Err(e) => self.msg.set(Some(clean(e))),
            }
            self.busy.set(None);
        });
    }

    fn take(self, v: GoLiveView) {
        self.form.set(HostingInput {
            hosting: v.target.clone(),
            platform: v.platform.clone(),
            server: v.server.clone(),
            ssh_user: v.ssh_user.clone(),
            ssh_port: Some(v.ssh_port),
            web_root: v.web_root.clone(),
            ssh_auth: v.ssh_auth.clone(),
            password: None,
            git_repo: v.git_repo.clone(),
            git_branch: v.git_branch.clone(),
            notes: v.notes.clone(),
        });
        self.site.set(Some(v.site.clone()));
        self.state.set(Some(v));
    }

    fn site(self) -> Option<String> {
        self.site.get_untracked()
    }
}

#[component]
pub fn GoLivePage() -> impl IntoView {
    let c = Ctx {
        site: RwSignal::new(None),
        busy: RwSignal::new(None),
        msg: RwSignal::new(None),
        ok: RwSignal::new(None),
        form: RwSignal::new(HostingInput::default()),
        state: RwSignal::new(None),
    };
    Effect::new(move |_| c.run("Loading…", Box::pin(go_live(None))));
    let adding = RwSignal::new(false);
    let new_name = RwSignal::new(String::new());
    let add_site = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let n = new_name.get_untracked();
        c.busy.set(Some("Adding the site…"));
        c.msg.set(None);
        leptos::task::spawn_local(async move {
            match create_site(n).await {
                Ok(id) => {
                    adding.set(false);
                    new_name.set(String::new());
                    c.busy.set(None);
                    c.run("Loading…", Box::pin(go_live(Some(id))));
                }
                Err(e) => {
                    c.msg.set(Some(clean(e)));
                    c.busy.set(None);
                }
            }
        });
    };

    view! {
        <section class="panel golive">
            <crate::pages::panels::SectionPlate no="6" title="Go live" lede="Sites are built and previewed here. When one's ready, publishing sends it to your own server over SSH, or to a GitHub repository your host deploys from."/>
            {move || c.state.get().map(|v| {
                let current = v.site.clone();
                view! {
                    <div class="site-switch" role="group" aria-label="Websites">
                        {v.sites.iter().map(|(id, name, _)| {
                            let (id2, on) = (id.clone(), *id == current);
                            view! {
                                <button type="button" class="site-chip" aria-pressed=on.to_string() on:click=move |_| c.run("Loading…", Box::pin(go_live(Some(id2.clone()))))>
                                    <strong>{name.clone()}</strong>
                                </button>
                            }
                        }).collect_view()}
                        <button type="button" class="site-chip add" on:click=move |_| adding.update(|a| *a = !*a)><crate::icons::Icon name="plus" size=14/>"Add a site"</button>
                    </div>
                }
            })}
            <Show when=move || adding.get()>
                <form class="add-site" on:submit=add_site>
                    <label>"Name"<input placeholder="Shop" maxlength="60" prop:value=move || new_name.get() on:input=move |ev| new_name.set(event_target_value(&ev))/></label>
                    <button class="btn primary" type="submit" disabled=move || { c.busy.get().is_some() || new_name.with(|n| n.trim().is_empty()) }>"Add site"</button>
                    <p class="hint">"Each site has its own pages and its own place to go live. Ask in chat to build its pages; publish it from Website."</p>
                </form>
            </Show>
            {move || c.busy.get().map(|b| view! { <p class="hint" role="status"><span class="spinner"></span>{b}</p> })}
            {move || c.msg.get().map(|m| view! { <p class="hint err" role="alert">{m}</p> })}
            {move || c.ok.get().map(|m| view! { <p class="ok-line" role="status">{m}</p> })}
            {move || c.state.get().map(|v| view! { <Connect v=v c=c/> })}
        </section>
    }
}

#[component]
fn Connect(v: GoLiveView, c: Ctx) -> impl IntoView {
    let on = move |h: &'static str| c.form.with(|f| f.hosting == h);
    let auth = move |a: &'static str| c.form.with(|f| f.ssh_auth == a);
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let f = c.form.get_untracked();
        c.form.update(|f| f.password = None);
        c.run("Saving…", Box::pin(go_live_hosting(c.site(), f)));
    };
    let test = move |_| {
        c.busy.set(Some("Connecting…"));
        c.msg.set(None);
        c.ok.set(None);
        leptos::task::spawn_local(async move {
            match go_live_test_server(c.site()).await {
                Ok(m) => c.ok.set(Some(m)),
                Err(e) => c.msg.set(Some(clean(e))),
            }
            c.busy.set(None);
            if let Ok(v) = go_live(c.site()).await {
                c.take(v);
            }
        });
    };
    let key = StoredValue::new(v.public_key.clone());
    let saved = StoredValue::new(v.target.clone());
    let has_password = v.has_password;
    let pinned = v.server_key_pinned;
    let status = match (&v.last_deploy_error, v.last_deploy_at, v.target.as_str()) {
        (Some(e), _, _) => Some((true, format!("Last send failed: {e}"))),
        (None, Some(_), "ssh") => Some((false, format!("Last send worked: {}@{}:{}", v.ssh_user, v.server, v.web_root))),
        (None, Some(_), "github") => Some((false, format!("Last push worked: github.com/{} ({})", v.git_repo, v.git_branch))),
        _ => None,
    };
    let field = move |label: &'static str, ph: &'static str, get: fn(&HostingInput) -> String, set: fn(&mut HostingInput, String)| view! {
        <label>{label}<input placeholder=ph spellcheck="false" autocomplete="off" prop:value=move || c.form.with(get) on:input=move |ev| { let t = event_target_value(&ev); c.form.update(|f| set(f, t)); }/></label>
    };
    view! {
        {status.map(|(bad, m)| view! { <p class=if bad { "hint err" } else { "ok-line" } role="status">{m}</p> })}
        <div class="golive-choices three">
            <button class="method" class:on=move || on("ssh") type="button" on:click=move |_| c.form.update(|f| f.hosting = "ssh".into())>
                <strong>"Your server (SSH)"</strong>
                <span>"A VPS or hosting plan with SSH access. Juggernaught copies the built site into the web folder."</span>
            </button>
            <button class="method" class:on=move || on("github") type="button" on:click=move |_| c.form.update(|f| f.hosting = "github".into())>
                <strong>"GitHub repository"</strong>
                <span>"Juggernaught pushes the built site to a branch. GitHub Pages, Netlify, Vercel or Cloudflare Pages deploy it from there."</span>
            </button>
            <button class="method" class:on=move || on("") type="button" on:click=move |_| c.form.update(|f| f.hosting = String::new())>
                <strong>"Not yet"</strong>
                <span>"Keep building and previewing here. Connect somewhere when it's time to go live."</span>
            </button>
        </div>
        <form class="host-form" on:submit=save>
            <Show when=move || on("ssh")>
                {field("Server address (IP or hostname)", "203.0.113.7", |f| f.server.clone(), |f, t| f.server = t)}
                {field("SSH user", "deploy", |f| f.ssh_user.clone(), |f, t| f.ssh_user = t)}
                <label>"SSH port"<input inputmode="numeric" placeholder="22" prop:value=move || c.form.with(|f| f.ssh_port.unwrap_or(22).to_string())
                    on:input=move |ev| { let p = event_target_value(&ev).trim().parse::<u16>().ok(); c.form.update(|f| f.ssh_port = p); }/></label>
                {field("Web folder", "/var/www/site or public_html", |f| f.web_root.clone(), |f, t| f.web_root = t)}
                <fieldset class="auth-choice">
                    <legend>"Log in with"</legend>
                    <label><input type="radio" name="ssh-auth" prop:checked=move || !auth("password") on:change=move |_| c.form.update(|f| f.ssh_auth = "key".into())/>"Juggernaught's key (recommended)"</label>
                    <label><input type="radio" name="ssh-auth" prop:checked=move || auth("password") on:change=move |_| c.form.update(|f| f.ssh_auth = "password".into())/>"Password"</label>
                </fieldset>
                <Show when=move || auth("password")>
                    <label>"SSH password"
                        <input type="password" autocomplete="new-password" spellcheck="false"
                            placeholder=if has_password { "Saved · type to replace" } else { "" }
                            prop:value=move || c.form.with(|f| f.password.clone().unwrap_or_default())
                            on:input=move |ev| { let t = event_target_value(&ev); c.form.update(|f| f.password = Some(t)); }/>
                    </label>
                </Show>
            </Show>
            <Show when=move || on("github")>
                {field("Repository", "yourname/your-site", |f| f.git_repo.clone(), |f, t| f.git_repo = t)}
                {field("Branch to publish to", "gh-pages", |f| f.git_branch.clone(), |f, t| f.git_branch = t)}
            </Show>
            <Show when=move || !on("")>
                {field("Platform", "Hetzner VPS with Caddy, cPanel, GitHub Pages, Netlify…", |f| f.platform.clone(), |f, t| f.platform = t)}
                <label class="wide">"Notes for the agent"
                    <textarea rows="4" maxlength="4000" placeholder="Anything about the setup: PHP version, a base path, where the domain is managed, what must not be overwritten…"
                        prop:value=move || c.form.with(|f| f.notes.clone()) on:input=move |ev| { let t = event_target_value(&ev); c.form.update(|f| f.notes = t); }></textarea>
                </label>
            </Show>
            <div class="row-actions">
                <button class="btn primary" type="submit" disabled=move || c.busy.get().is_some()>"Save"</button>
                {saved.with_value(|s| !s.is_empty()).then(|| view! {
                    <button class="btn ghost" type="button" disabled=move || c.busy.get().is_some() on:click=test>"Test connection"</button>
                })}
                {pinned.then(|| view! {
                    <button class="linkish" type="button" title="Only if you rebuilt or replaced the server"
                        on:click=move |_| c.run("Forgetting…", Box::pin(go_live_forget_server_key(c.site())))>"Forget server key"</button>
                })}
            </div>
        </form>
        <Show when=move || (on("ssh") && !auth("password")) || on("github")>
            {move || key.with_value(|k| !k.is_empty()).then(|| view! {
                <div class="ssh-key">
                    {move || if on("github") {
                        view! { <p><strong>"Juggernaught's key"</strong>" · on GitHub open the repository's Settings → Deploy keys → Add deploy key, paste this, and tick "<em>"Allow write access"</em>"."</p> }.into_any()
                    } else {
                        view! { <p><strong>"Juggernaught's key"</strong>" · add this line to "<code>"~/.ssh/authorized_keys"</code>" for the SSH user (cPanel: SSH Access → Import key). The private half never leaves this Mac."</p> }.into_any()
                    }}
                    <pre>{key.get_value()}</pre>
                    <button class="btn ghost small" type="button" on:click=move |_| crate::client::copy(&key.get_value())>"Copy key"</button>
                </div>
            })}
            {move || key.with_value(|k| k.is_empty()).then(|| view! { <p class="hint">"Save once and Juggernaught's key appears here to add."</p> })}
        </Show>
    }
}
