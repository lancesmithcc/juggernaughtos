//! Go live: put each website online at its own domain or subdomain, step by step.
//! Several sites can each have their own domain and their own hosting.
use crate::api::{
    create_site, go_live, go_live_check, go_live_domain, go_live_forget_server_key, go_live_forget_token, go_live_hosting, go_live_point, go_live_test_server, go_live_token, GoLiveStep,
    GoLiveView, HostingInput,
};
use leptos::prelude::*;

fn clean(e: ServerFnError) -> String {
    e.to_string().replace("error running server function: ", "")
}

type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = Result<GoLiveView, ServerFnError>>>>;

/// Everything the step cards share.
#[derive(Clone, Copy)]
struct Ctx {
    site: RwSignal<Option<String>>,
    domain: RwSignal<String>,
    token: RwSignal<String>,
    editing_domain: RwSignal<bool>,
    busy: RwSignal<Option<&'static str>>,
    msg: RwSignal<Option<String>>,
    ok: RwSignal<Option<String>>,
    form: RwSignal<HostingInput>,
    state: RwSignal<Option<GoLiveView>>,
    overview: Option<Resource<Result<crate::api::Overview, ServerFnError>>>,
}

impl Ctx {
    /// Run an action: shows what's happening, keeps the latest state.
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
        self.domain.set(v.domain.clone().unwrap_or_default());
        self.form.set(HostingInput {
            hosting: v.target.clone().unwrap_or_default(),
            platform: v.platform.clone(),
            server: v.server.clone(),
            ssh_user: v.ssh_user.clone(),
            ssh_port: Some(v.ssh_port),
            web_root: v.web_root.clone(),
        });
        self.site.set(Some(v.site.clone()));
        self.state.set(Some(v));
        if let Some(o) = self.overview {
            o.refetch();
        }
    }

    fn site(self) -> Option<String> {
        self.site.get_untracked()
    }
}

#[component]
pub fn GoLivePage() -> impl IntoView {
    let c = Ctx {
        site: RwSignal::new(None),
        domain: RwSignal::new(String::new()),
        token: RwSignal::new(String::new()),
        editing_domain: RwSignal::new(false),
        busy: RwSignal::new(None),
        msg: RwSignal::new(None),
        ok: RwSignal::new(None),
        form: RwSignal::new(HostingInput::default()),
        state: RwSignal::new(None),
        // The sidebar's "Needs you" badge reads the workspace overview.
        overview: use_context::<Resource<Result<crate::api::Overview, ServerFnError>>>(),
    };
    Effect::new(move |_| c.run("Loading…", Box::pin(go_live(None))));
    let adding = RwSignal::new(false);
    let new_name = RwSignal::new(String::new());
    let new_domain = RwSignal::new(String::new());
    let add_site = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let (n, d) = (new_name.get_untracked(), new_domain.get_untracked());
        c.busy.set(Some("Adding the site…"));
        c.msg.set(None);
        leptos::task::spawn_local(async move {
            match create_site(n, Some(d).filter(|d| !d.trim().is_empty())).await {
                Ok(id) => {
                    adding.set(false);
                    new_name.set(String::new());
                    new_domain.set(String::new());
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
            <crate::pages::panels::SectionPlate no="7" title="Go live" lede="Put each website online at its own domain or subdomain. I do the technical parts and tell you when I need you: making an account, paying, or pasting something in."/>
            {move || c.state.get().map(|v| {
                let current = v.site.clone();
                view! {
                    <div class="site-switch" role="group" aria-label="Websites">
                        {v.sites.iter().map(|(id, name, host)| {
                            let (id2, on) = (id.clone(), *id == current);
                            view! {
                                <button type="button" class="site-chip" aria-pressed=on.to_string() on:click=move |_| c.run("Loading…", Box::pin(go_live(Some(id2.clone()))))>
                                    <strong>{name.clone()}</strong><span>{if host.is_empty() { "no domain yet".to_string() } else { host.clone() }}</span>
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
                    <label>"Domain or subdomain (optional)"<input placeholder="shop.yourbusiness.com" inputmode="url" spellcheck="false" prop:value=move || new_domain.get() on:input=move |ev| new_domain.set(event_target_value(&ev))/></label>
                    <button class="btn primary" type="submit" disabled=move || { c.busy.get().is_some() || new_name.with(|n| n.trim().is_empty()) }>"Add site"</button>
                    <p class="hint">"Each site has its own pages, domain and hosting. Ask in chat to build its pages; publish it from Website."</p>
                </form>
            </Show>
            {move || c.busy.get().map(|b| view! { <p class="hint" role="status"><span class="spinner"></span>{b}</p> })}
            {move || c.msg.get().map(|m| view! { <p class="hint err" role="alert">{m}</p> })}
            {move || c.ok.get().map(|m| view! { <p class="ok-line" role="status">{m}</p> })}
            {move || c.state.get().map(|v| {
                let err = v.error.clone();
                view! {
                    {err.map(|e| view! { <p class="hint err" role="alert">{format!("Last check: {e}")}</p> })}
                    <ol class="golive-steps">
                        {v.steps.iter().enumerate().map(|(i, s)| view! { <StepCard n=i + 1 step=s.clone() v=v.clone() c=c/> }).collect_view()}
                    </ol>
                }
            })}
        </section>
    }
}

#[component]
fn StepCard(n: usize, step: GoLiveStep, v: GoLiveView, c: Ctx) -> impl IntoView {
    let status = step.status.clone();
    let label = match status.as_str() {
        "done" => "Done.",
        "needs_you" => "Waiting on you.",
        "waiting" => "I'm checking; nothing to do.",
        "active" => "Your next step.",
        _ => "After the step above.",
    };
    let check = move |_| c.run("Checking…", Box::pin(go_live_check(c.site())));
    let body = match (step.key.as_str(), status.as_str()) {
        ("domain", "active") => Some(domain_form(c).into_any()),
        ("domain", "done") => Some(view! {
            <Show when=move || c.editing_domain.get() fallback=move || view! {
                <button class="linkish" type="button" on:click=move |_| c.editing_domain.set(true)>"Use a different domain"</button>
            }>
                {domain_form(c)}
            </Show>
        }.into_any()),
        ("domain", "needs_you") => {
            let d = v.apex.clone().or(v.domain.clone()).unwrap_or_default();
            Some(view! {
                <ol class="golive-todo">
                    <li>"Open Cloudflare's domain page (it asks you to sign in or make a free account), search for "<strong>{d.clone()}</strong>", and buy it. You pay Cloudflare directly; I never see your card."</li>
                    <li>"Come back here. I check every few minutes and carry on by myself, or press Check now."</li>
                </ol>
                <div class="row-actions">
                    <a class="btn primary" href=v.buy_url.clone() target="_blank" rel="noopener noreferrer">{format!("Buy {d} on Cloudflare ↗")}</a>
                    <button class="btn ghost" type="button" disabled=move || c.busy.get().is_some() on:click=check>"I bought it · check now"</button>
                    <button class="linkish" type="button" on:click=move |_| c.editing_domain.set(true)>"Use a different domain"</button>
                </div>
                <Show when=move || c.editing_domain.get()>{domain_form(c)}</Show>
            }.into_any())
        }
        ("cloudflare", "needs_you") => Some(view! {
            <ol class="golive-todo">
                <li>"No Cloudflare account yet? "<a href=v.sign_up_url.clone() target="_blank" rel="noopener noreferrer">"Make a free one ↗"</a>" (no card needed)."</li>
                <li>
                    <a class="btn primary small" href=v.token_url.clone() target="_blank" rel="noopener noreferrer">"Create the token on Cloudflare ↗"</a>
                    <span class="hint">" It opens with the right permissions already ticked. Scroll down, press "<em>"Continue to summary"</em>", then "<em>"Create Token"</em>", and copy the token."</span>
                </li>
                <li>
                    "Paste it here:"
                    <form class="golive-inline" on:submit=move |ev: leptos::ev::SubmitEvent| {
                        ev.prevent_default();
                        let t = c.token.get_untracked();
                        c.token.set(String::new());
                        c.run("Connecting to Cloudflare…", Box::pin(go_live_token(c.site(), t)));
                    }>
                        <label class="sr-only" for="cf-token">"Cloudflare API token"</label>
                        <input id="cf-token" type="password" autocomplete="off" spellcheck="false" placeholder="Cloudflare API token"
                            prop:value=move || c.token.get() on:input=move |ev| c.token.set(event_target_value(&ev))/>
                        <button class="btn primary" type="submit" disabled=move || { c.busy.get().is_some() || c.token.with(|t| t.trim().is_empty()) }>"Connect"</button>
                    </form>
                    <span class="hint">"It stays encrypted on this box and only manages your domains' DNS. One connection covers every site."</span>
                </li>
            </ol>
        }.into_any()),
        ("cloudflare", "done") => Some(view! {
            <button class="linkish" type="button" on:click=move |_| c.run("Disconnecting…", Box::pin(go_live_forget_token(c.site())))>"Disconnect Cloudflare"</button>
        }.into_any()),
        ("dns", "needs_you") => {
            let ns = v.nameservers.clone();
            let current = v.current_ns.clone();
            Some(view! {
                <ol class="golive-todo">
                    <li>{format!("Sign in at {} and open {}'s DNS or nameserver settings.", v.registrar.clone().unwrap_or_else(|| "the company you bought the domain from".into()), v.apex.clone().or(v.domain.clone()).unwrap_or_default())}</li>
                    <li>"Choose custom nameservers and replace what's there with these two:"
                        <ul class="ns-list">{ns.into_iter().map(|n| { let cp = n.clone(); view! {
                            <li><code>{n}</code><button class="btn ghost small" type="button" on:click=move |_| crate::client::copy(&cp)>"Copy"</button></li>
                        } }).collect_view()}</ul>
                    </li>
                    <li>"Save. The switch can take a few hours; I keep checking and carry on when it's done."</li>
                </ol>
                {(!current.is_empty()).then(|| view! { <p class="hint">{format!("Right now the domain uses: {}", current.join(", "))}</p> })}
                <div class="row-actions"><button class="btn ghost" type="button" disabled=move || c.busy.get().is_some() on:click=check>"I changed them · check now"</button></div>
            }.into_any())
        }
        ("dns", "waiting") => Some(view! {
            <div class="row-actions"><button class="btn ghost" type="button" disabled=move || c.busy.get().is_some() on:click=check>"Check now"</button></div>
        }.into_any()),
        ("where", _) => Some(view! { <Hosting v=v.clone() c=c/> }.into_any()),
        ("point", s) if s != "done" && s != "todo" || !v.dns_records.is_empty() && s != "done" => {
            let records = v.dns_records.clone();
            let can = s == "active";
            Some(view! {
                {can.then(|| view! {
                    <div class="row-actions">
                        <button class="btn primary" type="button" disabled=move || c.busy.get().is_some()
                            on:click=move |_| c.run("Adding the DNS record on Cloudflare…", Box::pin(go_live_point(c.site())))>"Point the domain at my server"</button>
                    </div>
                })}
                {(!records.is_empty()).then(|| view! {
                    <details class="raw" open=!can>
                        <summary>"Or add the record yourself (any DNS provider)"</summary>
                        <ul class="ns-list">{records.into_iter().map(|r| view! { <li><code>{r}</code></li> }).collect_view()}</ul>
                        <p class="hint">"With Cloudflare, leave the orange cloud on: visitors get HTTPS and your server's address stays private. Set SSL/TLS to Full."</p>
                    </details>
                })}
            }.into_any())
        }
        _ => None,
    };
    view! {
        <li class="golive-step" data-status=status.clone()>
            <div class="golive-step-head">
                <span class="golive-num" aria-hidden="true">{n.to_string()}</span>
                <div>
                    <h2>{step.title.clone()}</h2>
                    {(!step.detail.is_empty()).then(|| view! { <p>{step.detail.clone()}</p> })}
                </div>
                <span class=format!("golive-badge note s-{status}")>{label}</span>
            </div>
            {body.map(|b| view! { <div class="golive-step-body">{b}</div> })}
        </li>
    }
}

/// Where the site lives: the three choices, the server form, Juggernaught's key
/// and (for a VPS) the commands that prepare it.
#[component]
fn Hosting(v: GoLiveView, c: Ctx) -> impl IntoView {
    let choose = move |h: &'static str| {
        c.form.update(|f| f.hosting = h.into());
        if h == "here" {
            let f = c.form.get_untracked();
            c.run("Saving…", Box::pin(go_live_hosting(c.site(), f)));
        }
    };
    let on = move |h: &'static str| c.form.with(|f| f.hosting == h);
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let f = c.form.get_untracked();
        c.run("Saving…", Box::pin(go_live_hosting(c.site(), f)));
    };
    let test = move |_| {
        c.busy.set(Some("Connecting to your server…"));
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
    // Shown inside <Show>, which re-renders: keep them in stored values.
    let key = StoredValue::new(v.public_key.clone());
    let setup = StoredValue::new(v.setup_commands.clone());
    let saved = StoredValue::new(v.target.clone().unwrap_or_default());
    let pinned = v.server_key_pinned;
    let field = move |label: &'static str, ph: &'static str, get: fn(&HostingInput) -> String, set: fn(&mut HostingInput, String)| view! {
        <label>{label}<input placeholder=ph spellcheck="false" autocomplete="off" prop:value=move || c.form.with(get) on:input=move |ev| { let t = event_target_value(&ev); c.form.update(|f| set(f, t)); }/></label>
    };
    view! {
        <div class="golive-choices three">
            <button class="method" class:on=move || on("vps") type="button" on:click=move |_| choose("vps")>
                <strong>"Cloudflare + your server (recommended)"</strong>
                <span>"A small VPS that's always on (Hetzner, DigitalOcean, Vultr… from about €5 a month). Cloudflare sits in front: free HTTPS, caching and protection. I send the site over SSH and point the domain."</span>
            </button>
            <button class="method" class:on=move || on("other") type="button" on:click=move |_| choose("other")>
                <strong>"Another host"</strong>
                <span>"Hosting you already pay for, with SSH access (cPanel hosts, SiteGround, Hostinger…). Tell me the host, its SSH details and web folder; I'll give you the DNS records."</span>
            </button>
            <button class="method" class:on=move || on("here") type="button" on:click=move |_| choose("here")>
                <strong>"This Juggernaught"</strong>
                <span>"Served by the same box as your workspace, once it's online at your domain."</span>
            </button>
        </div>
        <Show when=move || on("vps") || on("other")>
            <form class="host-form" on:submit=save>
                <Show when=move || on("other")>{field("Host's name", "SiteGround", |f| f.platform.clone(), |f, t| f.platform = t)}</Show>
                {field("Server address (IP or hostname)", "203.0.113.7", |f| f.server.clone(), |f, t| f.server = t)}
                {field("SSH user", "deploy", |f| f.ssh_user.clone(), |f, t| f.ssh_user = t)}
                <label>"SSH port"<input inputmode="numeric" placeholder="22" prop:value=move || c.form.with(|f| f.ssh_port.unwrap_or(22).to_string())
                    on:input=move |ev| { let p = event_target_value(&ev).trim().parse::<u16>().ok(); c.form.update(|f| f.ssh_port = p); }/></label>
                {field("Web folder", "/var/www/site or public_html", |f| f.web_root.clone(), |f, t| f.web_root = t)}
                <div class="row-actions">
                    <button class="btn primary" type="submit" disabled=move || c.busy.get().is_some()>"Save"</button>
                    {saved.with_value(|s| s == "vps" || s == "other").then(|| view! {
                        <button class="btn ghost" type="button" disabled=move || c.busy.get().is_some() on:click=test>"Test connection"</button>
                    })}
                    {pinned.then(|| view! {
                        <button class="linkish" type="button" title="Only if you rebuilt or replaced the server"
                            on:click=move |_| c.run("Forgetting…", Box::pin(go_live_forget_server_key(c.site())))>"Forget server key"</button>
                    })}
                </div>
            </form>
            {key.with_value(|k| !k.is_empty()).then(|| view! {
                <div class="ssh-key">
                    <p><strong>"Juggernaught's key"</strong>" · add this line to "<code>"~/.ssh/authorized_keys"</code>" for the SSH user (cPanel: SSH Access → Import key). It lets me log in without a password; the private half never leaves this box."</p>
                    <pre>{key.get_value()}</pre>
                    <button class="btn ghost small" type="button" on:click=move |_| crate::client::copy(&key.get_value())>"Copy key"</button>
                </div>
            })}
            {setup.with_value(|s| !s.is_empty()).then(|| view! {
                <details class="raw">
                    <summary>"New VPS? Commands to prepare it (Ubuntu or Debian)"</summary>
                    <pre class="setup">{setup.get_value()}</pre>
                    <button class="btn ghost small" type="button" on:click=move |_| crate::client::copy(&setup.get_value())>"Copy commands"</button>
                    <p class="hint">"Paste them into the server's terminal once (they need sudo). Then fill in the form above, Save and Test connection."</p>
                </details>
            })}
        </Show>
    }
}

fn domain_form(c: Ctx) -> impl IntoView {
    view! {
        <form class="golive-inline" on:submit=move |ev: leptos::ev::SubmitEvent| {
            ev.prevent_default();
            c.editing_domain.set(false);
            c.run("Looking up your domain…", Box::pin(go_live_domain(c.site(), c.domain.get_untracked())));
        }>
            <label class="sr-only" for="golive-domain">"Domain"</label>
            <input id="golive-domain" type="text" inputmode="url" autocomplete="off" spellcheck="false" placeholder="yourbusiness.com or shop.yourbusiness.com"
                prop:value=move || c.domain.get() on:input=move |ev| c.domain.set(event_target_value(&ev))/>
            <button class="btn primary" type="submit" disabled=move || { c.busy.get().is_some() || c.domain.with(|d| d.trim().is_empty()) }>"Continue"</button>
        </form>
        <p class="hint">"A subdomain works too (shop.yourbusiness.com). Don't have a domain yet? Type the name you'd like and I'll check if it's free."</p>
    }
}
