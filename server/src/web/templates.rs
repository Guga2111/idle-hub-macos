use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::service::PublicDevice;
use crate::web::percent_encode_query_value;

pub struct AccountPageData<'a> {
    pub email: &'a str,
    pub user_created_at: DateTime<Utc>,
    pub active_sessions: i64,
    pub active_devices: i64,
    pub recovery_code_created_at: Option<DateTime<Utc>>,
    pub devices: &'a [PublicDevice],
    pub notice_message: Option<&'a str>,
    pub csrf_token: &'a str,
}

pub struct DeviceLinkPageData<'a> {
    pub email: &'a str,
    pub request_id: Uuid,
    pub state: &'a str,
    pub device_name: &'a str,
    pub redirect_uri: &'a str,
    pub expires_at: DateTime<Utc>,
    pub csrf_token: &'a str,
    pub current_link_path: &'a str,
    pub error_message: Option<&'a str>,
}

pub fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            other => out.push(other),
        }
    }
    out
}

fn format_utc(dt: DateTime<Utc>) -> String {
    dt.format("%d/%m/%Y às %H:%M UTC").to_string()
}

fn render_layout(
    title: &str,
    active_nav: &str,
    wide: bool,
    include_copy_script: bool,
    logged_in_email: Option<&str>,
    body: &str,
) -> String {
    let nav_html = if let Some(email) = logged_in_email {
        format!(
            r#"<nav class="nav-links" aria-label="Navegação da conta">
        <a href="/conta"{}>Minha conta</a>
        <a href="/recuperar"{}>Recuperação</a>
        <span class="hint">{}</span>
      </nav>"#,
            if active_nav == "conta" {
                r#" aria-current="page""#
            } else {
                ""
            },
            if active_nav == "recuperar" {
                r#" aria-current="page""#
            } else {
                ""
            },
            escape_html(email),
        )
    } else {
        format!(
            r#"<nav class="nav-links" aria-label="Navegação principal">
        <a href="/login"{}>Entrar</a>
        <a href="/cadastro"{}>Criar conta</a>
        <a href="/recuperar"{}>Recuperar conta</a>
      </nav>"#,
            if active_nav == "login" {
                r#" aria-current="page""#
            } else {
                ""
            },
            if active_nav == "cadastro" {
                r#" aria-current="page""#
            } else {
                ""
            },
            if active_nav == "recuperar" {
                r#" aria-current="page""#
            } else {
                ""
            },
        )
    };

    let shell_class = if wide { "shell shell-wide" } else { "shell" };
    let script_tag = if include_copy_script {
        r#"<script src="/assets/copy.js" defer></script>"#
    } else {
        ""
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="pt-BR">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{title} — Idle Hub</title>
  <link rel="stylesheet" href="/assets/style.css">
  {script_tag}
</head>
<body>
  <header class="topbar">
    <div class="topbar-inner">
      <a class="brand" href="/">
        <span class="brand-mark" aria-hidden="true">IH</span>
        <span>Idle Hub</span>
      </a>
      {nav_html}
    </div>
  </header>
  <main class="{shell_class}">
    {body}
  </main>
</body>
</html>
"#,
        title = escape_html(title),
        script_tag = script_tag,
        nav_html = nav_html,
        shell_class = shell_class,
        body = body,
    )
}

fn render_alert(kind: &str, message: Option<&str>) -> String {
    let Some(msg) = message else {
        return String::new();
    };
    let role = if kind == "error" { "alert" } else { "status" };
    format!(
        r#"<div class="alert alert-{kind}" role="{role}" aria-live="polite">{}</div>"#,
        escape_html(msg)
    )
}

fn render_hidden_next_input(next: Option<&str>) -> String {
    match next {
        Some(path) => format!(
            r#"<input type="hidden" name="next" value="{}">"#,
            escape_html(path)
        ),
        None => String::new(),
    }
}

fn with_next_query(base: &str, next: Option<&str>) -> String {
    match next {
        Some(path) => {
            let sep = if base.contains('?') { '&' } else { '?' };
            format!("{base}{sep}next={}", percent_encode_query_value(path))
        }
        None => base.to_string(),
    }
}

pub fn render_register_page(
    email_value: &str,
    csrf_token: &str,
    error_message: Option<&str>,
    next_path: Option<&str>,
) -> String {
    let login_href = with_next_query("/login", next_path);
    let recover_href = with_next_query("/recuperar", next_path);
    let link_notice = if next_path.is_some() {
        render_alert(
            "ok",
            Some("Crie sua conta para concluir o vínculo do seu Mac no Idle Hub."),
        )
    } else {
        String::new()
    };
    let body = format!(
        r#"<section class="card">
      <h1>Criar conta no Idle Hub</h1>
      <p class="subtitle">
        Seu e-mail funciona apenas como identificador da conta. Nenhum e-mail é enviado.
        Ao concluir, você receberá um código de recuperação de uso único para guardar.
      </p>
      {link_notice}
      {alert}
      <form method="post" action="/cadastro" novalidate>
        <input type="hidden" name="csrf_token" value="{csrf}">
        {next_input}
        <div class="field">
          <label for="email">E-mail (identificador)</label>
          <input
            id="email"
            name="email"
            type="email"
            required
            autocomplete="email"
            maxlength="254"
            value="{email}"
            placeholder="voce@exemplo.com"
          >
        </div>
        <div class="field">
          <label for="password">Senha</label>
          <input
            id="password"
            name="password"
            type="password"
            required
            autocomplete="new-password"
            minlength="12"
            maxlength="128"
          >
          <p class="hint">
            Use pelo menos 12 caracteres (até 128). Frases longas com espaços são aceitas;
            não exigimos maiúsculas, números ou símbolos.
          </p>
        </div>
        <div class="field">
          <label for="password_confirm">Confirmar senha</label>
          <input
            id="password_confirm"
            name="password_confirm"
            type="password"
            required
            autocomplete="new-password"
            minlength="12"
            maxlength="128"
          >
        </div>
        <button class="btn btn-primary btn-full" type="submit">Criar conta e gerar código</button>
      </form>
      <div class="card-footer">
        <span>Já possui uma conta? <a href="{login_href}">Entrar</a></span>
        <span>Esqueceu sua senha? <a href="{recover_href}">Recuperar com código de uso único</a></span>
      </div>
    </section>"#,
        link_notice = link_notice,
        alert = render_alert("error", error_message),
        csrf = escape_html(csrf_token),
        next_input = render_hidden_next_input(next_path),
        email = escape_html(email_value),
        login_href = escape_html(&login_href),
        recover_href = escape_html(&recover_href),
    );
    render_layout("Criar conta", "cadastro", false, false, None, &body)
}

pub fn render_register_success_page(
    email: &str,
    recovery_code: &str,
    next_path: Option<&str>,
) -> String {
    let (continue_href, continue_label) = match next_path {
        Some(path) => (path, "Já guardei o código — continuar vínculo do Mac"),
        None => ("/conta", "Já guardei o código — ir para minha conta"),
    };
    let body = format!(
        r#"<section class="card">
      <h1>Conta criada com sucesso</h1>
      <p class="subtitle">
        Sua conta <strong>{email}</strong> está ativa e sua sessão já foi iniciada neste navegador.
      </p>
      <div class="alert alert-warning" role="alert">
        <strong>Guarde este código agora.</strong> Ele é exibido uma única vez, fica armazenado
        no servidor apenas como hash e não é enviado por e-mail. Se perder a senha e este código,
        não será possível recuperar a conta.
      </div>
      <div class="recovery-box">
        <div class="recovery-label">Código de recuperação de uso único</div>
        <code id="recovery-code-value" class="recovery-code">{code}</code>
        <div>
          <button class="btn btn-secondary" type="button" data-copy-target="recovery-code-value">
            Copiar código
          </button>
          <span id="copy-status" class="copy-status" aria-live="polite"></span>
        </div>
      </div>
      <div class="actions-row">
        <a class="btn btn-primary btn-full" href="{continue_href}">{continue_label}</a>
      </div>
    </section>"#,
        email = escape_html(email),
        code = escape_html(recovery_code),
        continue_href = escape_html(continue_href),
        continue_label = escape_html(continue_label),
    );
    render_layout(
        "Guarde seu código de recuperação",
        "conta",
        false,
        true,
        Some(email),
        &body,
    )
}

pub fn render_login_page(
    email_value: &str,
    csrf_token: &str,
    error_message: Option<&str>,
    notice_message: Option<&str>,
    next_path: Option<&str>,
) -> String {
    let register_href = with_next_query("/cadastro", next_path);
    let recover_href = with_next_query("/recuperar", next_path);
    let body = format!(
        r#"<section class="card">
      <h1>Entrar no Idle Hub</h1>
      <p class="subtitle">
        Acesse sua conta do hub com seu e-mail e senha.
      </p>
      {notice}
      {error}
      <form method="post" action="/login" novalidate>
        <input type="hidden" name="csrf_token" value="{csrf}">
        {next_input}
        <div class="field">
          <label for="email">E-mail</label>
          <input
            id="email"
            name="email"
            type="email"
            required
            autocomplete="username"
            maxlength="254"
            value="{email}"
            placeholder="voce@exemplo.com"
          >
        </div>
        <div class="field">
          <label for="password">Senha</label>
          <input
            id="password"
            name="password"
            type="password"
            required
            autocomplete="current-password"
            maxlength="128"
          >
        </div>
        <button class="btn btn-primary btn-full" type="submit">Entrar</button>
      </form>
      <div class="card-footer">
        <span>Ainda não tem conta? <a href="{register_href}">Criar conta</a></span>
        <span>Perdeu a senha? <a href="{recover_href}">Recuperar conta com código</a></span>
      </div>
    </section>"#,
        notice = render_alert("ok", notice_message),
        error = render_alert("error", error_message),
        csrf = escape_html(csrf_token),
        next_input = render_hidden_next_input(next_path),
        email = escape_html(email_value),
        register_href = escape_html(&register_href),
        recover_href = escape_html(&recover_href),
    );
    render_layout("Entrar", "login", false, false, None, &body)
}

pub fn render_recover_page(
    email_value: &str,
    csrf_token: &str,
    error_message: Option<&str>,
    logged_in_email: Option<&str>,
    next_path: Option<&str>,
) -> String {
    let login_href = with_next_query("/login", next_path);
    let register_href = with_next_query("/cadastro", next_path);
    let body = format!(
        r#"<section class="card">
      <h1>Recuperar conta sem e-mail</h1>
      <p class="subtitle">
        Informe seu e-mail, o código de recuperação de uso único e defina uma nova senha.
        O código usado será invalidado, todas as sessões anteriores serão encerradas e um
        novo código substituto será gerado.
      </p>
      {error}
      <form method="post" action="/recuperar" novalidate>
        <input type="hidden" name="csrf_token" value="{csrf}">
        {next_input}
        <div class="field">
          <label for="email">E-mail da conta</label>
          <input
            id="email"
            name="email"
            type="email"
            required
            autocomplete="username"
            maxlength="254"
            value="{email}"
            placeholder="voce@exemplo.com"
          >
        </div>
        <div class="field">
          <label for="recovery_code">Código de recuperação</label>
          <input
            id="recovery_code"
            name="recovery_code"
            class="mono"
            type="text"
            required
            autocomplete="off"
            spellcheck="false"
            placeholder="XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"
          >
          <p class="hint">
            Hífens e letras maiúsculas ou minúsculas são aceitos. Cada código funciona apenas uma vez.
          </p>
        </div>
        <div class="field">
          <label for="new_password">Nova senha</label>
          <input
            id="new_password"
            name="new_password"
            type="password"
            required
            autocomplete="new-password"
            minlength="12"
            maxlength="128"
          >
          <p class="hint">
            Mínimo de 12 caracteres (até 128). Frases com espaços são aceitas, sem regras arbitrárias de composição.
          </p>
        </div>
        <div class="field">
          <label for="new_password_confirm">Confirmar nova senha</label>
          <input
            id="new_password_confirm"
            name="new_password_confirm"
            type="password"
            required
            autocomplete="new-password"
            minlength="12"
            maxlength="128"
          >
        </div>
        <button class="btn btn-primary btn-full" type="submit">Redefinir senha e gerar novo código</button>
      </form>
      <div class="card-footer">
        <span>Lembrou a senha? <a href="{login_href}">Voltar para o login</a></span>
        <span>Não tem conta? <a href="{register_href}">Criar conta</a></span>
      </div>
    </section>"#,
        error = render_alert("error", error_message),
        csrf = escape_html(csrf_token),
        next_input = render_hidden_next_input(next_path),
        email = escape_html(email_value),
        login_href = escape_html(&login_href),
        register_href = escape_html(&register_href),
    );
    render_layout(
        "Recuperar conta",
        "recuperar",
        false,
        false,
        logged_in_email,
        &body,
    )
}

pub fn render_recover_success_page(
    email: &str,
    new_recovery_code: &str,
    sessions_revoked: u64,
    next_path: Option<&str>,
) -> String {
    let sessions_msg = if sessions_revoked == 1 {
        "1 sessão web anterior foi encerrada."
    } else if sessions_revoked > 1 {
        "Todas as sessões web anteriores foram encerradas."
    } else {
        "Nenhuma sessão web anterior estava ativa."
    };
    let login_href = with_next_query("/login?recovered=1", next_path);

    let body = format!(
        r#"<section class="card">
      <h1>Senha redefinida</h1>
      <p class="subtitle">
        A senha da conta <strong>{email}</strong> foi atualizada e o código anterior foi
        invalidado permanentemente. {sessions_msg}
      </p>
      <div class="alert alert-warning" role="alert">
        <strong>Guarde seu novo código de recuperação agora.</strong> O código antigo não
        funciona mais. Este novo código é exibido uma única vez e não é enviado por e-mail.
      </div>
      <div class="recovery-box">
        <div class="recovery-label">Novo código de recuperação de uso único</div>
        <code id="recovery-code-value" class="recovery-code">{code}</code>
        <div>
          <button class="btn btn-secondary" type="button" data-copy-target="recovery-code-value">
            Copiar novo código
          </button>
          <span id="copy-status" class="copy-status" aria-live="polite"></span>
        </div>
      </div>
      <div class="actions-row">
        <a class="btn btn-primary btn-full" href="{login_href}">Entrar com a nova senha</a>
      </div>
    </section>"#,
        email = escape_html(email),
        sessions_msg = sessions_msg,
        code = escape_html(new_recovery_code),
        login_href = escape_html(&login_href),
    );
    render_layout(
        "Novo código de recuperação",
        "recuperar",
        false,
        true,
        None,
        &body,
    )
}

pub fn render_device_link_approve_page(data: &DeviceLinkPageData<'_>) -> String {
    let body = format!(
        r#"<section class="card">
      <h1>Vincular Mac ao Idle Hub</h1>
      <p class="subtitle">
        O aplicativo <strong>Idle Hub para macOS</strong> solicitou autorização para vincular este Mac
        à conta <strong>{email}</strong>.
      </p>
      {error}
      <ul class="meta-list">
        <li class="meta-item">
          <span class="meta-key">Conta selecionada</span>
          <span class="meta-val">{email}</span>
        </li>
        <li class="meta-item">
          <span class="meta-key">Retorno local do aplicativo</span>
          <span class="meta-val">{redirect_uri}</span>
        </li>
        <li class="meta-item">
          <span class="meta-key">Solicitação válida até</span>
          <span class="meta-val">{expires}</span>
        </li>
      </ul>

      <form method="post" action="/vincular" class="link-decision-form" novalidate>
        <input type="hidden" name="csrf_token" value="{csrf}">
        <input type="hidden" name="request_id" value="{request_id}">
        <input type="hidden" name="state" value="{state}">
        <div class="field">
          <label for="device_name">Nome do Mac nesta conta</label>
          <input
            id="device_name"
            name="device_name"
            type="text"
            maxlength="80"
            value="{device_name}"
            placeholder="Ex.: MacBook Pro de Trabalho"
          >
          <p class="hint">
            A credencial será guardada localmente nas Chaves do macOS (Keychain). Você poderá revogar este vínculo a qualquer momento em Minha conta.
          </p>
        </div>
        <div class="actions-row">
          <button class="btn btn-primary" type="submit" name="action" value="approve">
            Autorizar este Mac
          </button>
          <button class="btn btn-secondary" type="submit" name="action" value="deny">
            Recusar
          </button>
        </div>
      </form>

      <div class="card-footer">
        <form class="inline-form" method="post" action="/logout">
          <input type="hidden" name="csrf_token" value="{csrf}">
          <input type="hidden" name="next" value="{current_link_path}">
          <span>Não é a conta certa? <button class="btn-link" type="submit">Entrar com outra conta</button></span>
        </form>
      </div>
    </section>"#,
        email = escape_html(data.email),
        error = render_alert("error", data.error_message),
        redirect_uri = escape_html(data.redirect_uri),
        expires = escape_html(&format_utc(data.expires_at)),
        csrf = escape_html(data.csrf_token),
        request_id = escape_html(&data.request_id.to_string()),
        state = escape_html(data.state),
        device_name = escape_html(data.device_name),
        current_link_path = escape_html(data.current_link_path),
    );
    render_layout(
        "Vincular Mac",
        "conta",
        false,
        false,
        Some(data.email),
        &body,
    )
}

pub fn render_device_link_error_page(message: &str, logged_in_email: Option<&str>) -> String {
    let action_href = if logged_in_email.is_some() {
        "/conta"
    } else {
        "/login"
    };
    let action_label = if logged_in_email.is_some() {
        "Voltar para minha conta"
    } else {
        "Ir para o login"
    };
    let body = format!(
        r#"<section class="card">
      <h1>Não foi possível continuar o vínculo</h1>
      {error}
      <p class="subtitle">
        Por segurança, cada solicitação de vínculo tem validade curta e uso único, vinculada à tentativa iniciada no aplicativo Idle Hub.
      </p>
      <div class="actions-row">
        <a class="btn btn-primary btn-full" href="{action_href}">{action_label}</a>
      </div>
    </section>"#,
        error = render_alert("error", Some(message)),
        action_href = action_href,
        action_label = action_label,
    );
    render_layout(
        "Vínculo indisponível",
        "conta",
        false,
        false,
        logged_in_email,
        &body,
    )
}

pub fn render_account_page(data: &AccountPageData<'_>) -> String {
    let recovery_status = match data.recovery_code_created_at {
        Some(dt) => format!(
            "Ativo (somente hash armazenado; emitido em {})",
            format_utc(dt)
        ),
        None => "Nenhum código ativo".to_string(),
    };

    let devices_html = if data.devices.is_empty() {
        r#"<p>Nenhum Mac vinculado ainda. Abra o aplicativo <strong>Idle Hub</strong> no seu Mac para iniciar o vínculo pelo navegador padrão.</p>"#
            .to_string()
    } else {
        let mut items = String::from(r#"<ul class="device-list">"#);
        for dev in data.devices {
            let (badge_class, badge_text, action_html) = if let Some(revoked_at) = dev.revoked_at {
                (
                    "badge badge-revoked",
                    format!("Revogado em {}", format_utc(revoked_at)),
                    String::new(),
                )
            } else {
                (
                    "badge badge-active",
                    "Ativo".to_string(),
                    format!(
                        r#"<form class="inline-form" method="post" action="/conta/dispositivos/{id}/revogar">
                  <input type="hidden" name="csrf_token" value="{csrf}">
                  <button class="btn btn-danger btn-sm" type="submit">Revogar vínculo</button>
                </form>"#,
                        id = escape_html(&dev.id.to_string()),
                        csrf = escape_html(data.csrf_token),
                    ),
                )
            };

            items.push_str(&format!(
                r#"<li class="device-item">
              <div class="device-info">
                <div class="device-title">
                  <strong>{name}</strong>
                  <span class="{badge_class}">{badge_text}</span>
                </div>
                <div class="device-meta">
                  macOS · Vinculado em {created} · Última verificação em {last_seen}
                </div>
              </div>
              <div class="device-actions">
                {action_html}
              </div>
            </li>"#,
                name = escape_html(&dev.device_name),
                badge_class = badge_class,
                badge_text = escape_html(&badge_text),
                created = escape_html(&format_utc(dev.created_at)),
                last_seen = escape_html(&format_utc(dev.last_seen_at)),
                action_html = action_html,
            ));
        }
        items.push_str("</ul>");
        items
    };

    let body = format!(
        r#"<section class="card">
      <h1>Sua conta no Idle Hub</h1>
      <p class="subtitle">
        Sessão web autenticada. Seu e-mail é usado apenas como identificador — o hub não envia
        e-mails automáticos.
      </p>
      {notice}
      <ul class="meta-list">
        <li class="meta-item">
          <span class="meta-key">Identificador (e-mail)</span>
          <span class="meta-val">{email}</span>
        </li>
        <li class="meta-item">
          <span class="meta-key">Conta criada em</span>
          <span class="meta-val">{created}</span>
        </li>
        <li class="meta-item">
          <span class="meta-key">Sessões web ativas</span>
          <span class="meta-val">{sessions}</span>
        </li>
        <li class="meta-item">
          <span class="meta-key">Macs vinculados ativos</span>
          <span class="meta-val">{active_devices}</span>
        </li>
        <li class="meta-item">
          <span class="meta-key">Código de recuperação</span>
          <span class="meta-val">{recovery_status}</span>
        </li>
      </ul>

      <div class="section-card">
        <h2>Dispositivos macOS vinculados</h2>
        {devices_html}
      </div>

      <div class="actions-row">
        <a class="btn btn-secondary" href="/recuperar">Redefinir senha com código</a>
        <form class="inline-form" method="post" action="/logout">
          <input type="hidden" name="csrf_token" value="{csrf}">
          <button class="btn btn-primary" type="submit">Sair da conta</button>
        </form>
      </div>
    </section>"#,
        notice = render_alert("ok", data.notice_message),
        email = escape_html(data.email),
        created = escape_html(&format_utc(data.user_created_at)),
        sessions = data.active_sessions,
        active_devices = data.active_devices,
        recovery_status = escape_html(&recovery_status),
        devices_html = devices_html,
        csrf = escape_html(data.csrf_token),
    );
    render_layout("Minha conta", "conta", true, false, Some(data.email), &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_xss_payloads_strictly() {
        let escaped = escape_html(r#"<script>alert("x&y'z")</script>"#);
        assert_eq!(
            escaped,
            "&lt;script&gt;alert(&quot;x&amp;y&#x27;z&quot;)&lt;/script&gt;"
        );
    }

    #[test]
    fn register_page_never_renders_raw_script_tags() {
        let html = render_register_page(
            r#"" onmouseover="alert(1)"#,
            "csrf_token_123",
            Some("<img src=x onerror=alert(1)>"),
            None,
        );
        assert!(!html.contains("<img src=x"));
        assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(html.contains("&quot; onmouseover=&quot;alert(1)"));
    }
}
