use chrono::{DateTime, Utc};

pub struct AccountPageData<'a> {
    pub email: &'a str,
    pub user_created_at: DateTime<Utc>,
    pub active_sessions: i64,
    pub recovery_code_created_at: Option<DateTime<Utc>>,
    pub csrf_token: &'a str,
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

pub fn render_register_page(
    email_value: &str,
    csrf_token: &str,
    error_message: Option<&str>,
) -> String {
    let body = format!(
        r#"<section class="card">
      <h1>Criar conta no Idle Hub</h1>
      <p class="subtitle">
        Seu e-mail funciona apenas como identificador da conta. Nenhum e-mail é enviado.
        Ao concluir, você receberá um código de recuperação de uso único para guardar.
      </p>
      {alert}
      <form method="post" action="/cadastro" novalidate>
        <input type="hidden" name="csrf_token" value="{csrf}">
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
        <span>Já possui uma conta? <a href="/login">Entrar</a></span>
        <span>Esqueceu sua senha? <a href="/recuperar">Recuperar com código de uso único</a></span>
      </div>
    </section>"#,
        alert = render_alert("error", error_message),
        csrf = escape_html(csrf_token),
        email = escape_html(email_value),
    );
    render_layout("Criar conta", "cadastro", false, false, None, &body)
}

pub fn render_register_success_page(email: &str, recovery_code: &str) -> String {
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
        <a class="btn btn-primary btn-full" href="/conta">Já guardei o código — ir para minha conta</a>
      </div>
    </section>"#,
        email = escape_html(email),
        code = escape_html(recovery_code),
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
) -> String {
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
        <span>Ainda não tem conta? <a href="/cadastro">Criar conta</a></span>
        <span>Perdeu a senha? <a href="/recuperar">Recuperar conta com código</a></span>
      </div>
    </section>"#,
        notice = render_alert("ok", notice_message),
        error = render_alert("error", error_message),
        csrf = escape_html(csrf_token),
        email = escape_html(email_value),
    );
    render_layout("Entrar", "login", false, false, None, &body)
}

pub fn render_recover_page(
    email_value: &str,
    csrf_token: &str,
    error_message: Option<&str>,
    logged_in_email: Option<&str>,
) -> String {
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
        <span>Lembrou a senha? <a href="/login">Voltar para o login</a></span>
        <span>Não tem conta? <a href="/cadastro">Criar conta</a></span>
      </div>
    </section>"#,
        error = render_alert("error", error_message),
        csrf = escape_html(csrf_token),
        email = escape_html(email_value),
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
) -> String {
    let sessions_msg = if sessions_revoked == 1 {
        "1 sessão web anterior foi encerrada."
    } else if sessions_revoked > 1 {
        "Todas as sessões web anteriores foram encerradas."
    } else {
        "Nenhuma sessão web anterior estava ativa."
    };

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
        <a class="btn btn-primary btn-full" href="/login?recovered=1">Entrar com a nova senha</a>
      </div>
    </section>"#,
        email = escape_html(email),
        sessions_msg = sessions_msg,
        code = escape_html(new_recovery_code),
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

pub fn render_account_page(data: &AccountPageData<'_>) -> String {
    let recovery_status = match data.recovery_code_created_at {
        Some(dt) => format!(
            "Ativo (somente hash armazenado; emitido em {})",
            format_utc(dt)
        ),
        None => "Nenhum código ativo".to_string(),
    };

    let body = format!(
        r#"<section class="card">
      <h1>Sua conta no Idle Hub</h1>
      <p class="subtitle">
        Sessão web autenticada. Seu e-mail é usado apenas como identificador — o hub não envia
        e-mails automáticos.
      </p>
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
          <span class="meta-key">Código de recuperação</span>
          <span class="meta-val">{recovery_status}</span>
        </li>
      </ul>

      <div class="section-card">
        <h2>Dispositivos macOS vinculados</h2>
        <p>
          O vínculo e a revogação de Macs pelo navegador padrão serão integrados na próxima etapa.
          Sua conta e sessão web já estão prontas para esse fluxo.
        </p>
      </div>

      <div class="actions-row">
        <a class="btn btn-secondary" href="/recuperar">Redefinir senha com código</a>
        <form class="inline-form" method="post" action="/logout">
          <input type="hidden" name="csrf_token" value="{csrf}">
          <button class="btn btn-primary" type="submit">Sair da conta</button>
        </form>
      </div>
    </section>"#,
        email = escape_html(data.email),
        created = escape_html(&format_utc(data.user_created_at)),
        sessions = data.active_sessions,
        recovery_status = escape_html(&recovery_status),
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
        );
        assert!(!html.contains("<img src=x"));
        assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(html.contains("&quot; onmouseover=&quot;alert(1)"));
    }
}
