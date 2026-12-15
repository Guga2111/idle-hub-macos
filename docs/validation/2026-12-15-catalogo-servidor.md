# Validação #267 (parte 1/2) — Catálogo curado publicado pelo serviço do hub

**Data:** 15/12/2026  
**Tarefa Oriens:** #267 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `782f341` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão — Catálogo e votação no TopIdle](../plans/2026-12-13-idle-hub-macos-design.md#catálogo-e-votação-no-topidle)  
- [Notas de release do MVP — jogos testados](../release/mvp-dmg.md#jogos-testados-e-compatibilidade-conhecida)

Esta parte cobre apenas o servidor (`server/`). O consumo e o armazenamento local no app (`app/`) ficam para a parte 2/2, e os links de votação para a #268.

---

## 1. Resumo da entrega

- **`GET /api/v1/catalog`**: endpoint público (sem cookie nem credencial), somente leitura, que publica o catálogo curado em JSON. `HEAD` é atendido automaticamente; outros métodos respondem `405`.
- **Fonte dos dados:** arquivo versionado [`server/assets/catalog.json`](../../server/assets/catalog.json), embutido no binário com `include_str!` (o `Dockerfile` já copia `assets/`). O catálogo é validado ao montar o router: se o arquivo for inválido, o servidor não sobe e o teste `catalog::tests::embedded_catalog_is_valid_and_has_only_documented_results` falha no CI.
- **Cache HTTP:** a resposta é serializada uma única vez na inicialização. O `ETag` forte é o SHA-256 do corpo publicado. `If-None-Match` com o mesmo `ETag` (inclusive `W/"..."`, listas e `*`) recebe `304 Not Modified` sem corpo. `Cache-Control: public, max-age=300`, o mesmo usado pelos assets estáticos. Os demais cabeçalhos de segurança (`nosniff`, `X-Frame-Options`, CSP, `Referrer-Policy`) continuam vindo do middleware comum.

### Por que arquivo versionado e não tabela PostgreSQL

O catálogo é curadoria editorial, pequeno, sem tela de administração e alterado só com novas evidências de teste. Um arquivo no repositório passa por revisão de PR e pelo CI e é publicado pelo deploy normal. Também não exige migration, seed nem escrita no banco, e o endpoint continua respondendo mesmo com o PostgreSQL indisponível. Uma tabela só traria custo (migration, seed, consulta por requisição) sem caso de uso que a justifique hoje.

---

## 2. Formato da resposta

```json
{
  "version": "2026-12-15.1",
  "games": [
    {
      "id": "evolve-idle",
      "name": "Evolve Idle",
      "category": "Incremental",
      "url": "https://pmotschmann.github.io/Evolve/",
      "compatibility": {
        "status": "compativel",
        "tested_at": "2026-12-13",
        "notes": "4 sessões simultâneas em perfis isolados ..."
      },
      "topidle_slug": null
    }
  ]
}
```

| Campo | Regra validada |
| --- | --- |
| `version` | Identificador do catálogo: até 64 caracteres `a-z`, `0-9`, `-` e `.`, começando e terminando com letra ou dígito. Incrementar a cada mudança editorial (o `ETag` muda de qualquer forma, porque deriva do conteúdo). |
| `games` | Lista não vazia. Campos desconhecidos ou ausentes são rejeitados. |
| `id` | Slug estável e único (`a-z`, `0-9`, `-`, até 64). Não renomear: o app usa esse valor como referência. |
| `name` | Obrigatório, até 80 caracteres, sem caracteres de controle nem espaços nas bordas. |
| `category` | Obrigatório, até 40 caracteres, mesmas regras de texto. |
| `url` | URL oficial: precisa ser `https://` com host e sem usuário/senha embutidos (mesma política do app). |
| `compatibility.status` | `compativel`, `com_restricoes`, `incompativel` ou `nao_testado`. |
| `compatibility.tested_at` | Data `AAAA-MM-DD` do teste no Mac. Obrigatória para jogos testados e precisa ser `null` em `nao_testado`. |
| `compatibility.notes` | Até 500 caracteres. Obrigatória para jogos testados, com a evidência (tarefa/validação). Pode ser vazia em `nao_testado`. |
| `topidle_slug` | Identificador do jogo no TopIdle (usado na #268). `null` enquanto não houver vínculo. Se preenchido, é um slug único. |

### Conteúdo inicial

Entraram só os jogos com evidência documentada em `docs/validation/` e em `docs/release/mvp-dmg.md`. Nenhum resultado foi inventado:

| `id` | Status | `tested_at` | Evidência |
| --- | --- | --- | --- |
| `evolve-idle` | `compativel` | `2026-12-13` | Validações #260, #261 e #262 |
| `trimps` | `compativel` | `2026-12-13` | Validações #261 e #262 |

Os dois jogos ficam com `topidle_slug: null` até a #268. Jogos futuros sem teste no Mac devem entrar como `nao_testado`.

**Atualização (#268, versão `2026-12-15.2`):** entrou `foliary` como `nao_testado`, com `topidle_slug` `foliary-a-colonia-ganha-vida-ba190b`. A fonte e o link estão na [validação da votação no TopIdle, seção 6](2026-12-15-topidle-votacao.md#6-foliary-com-votação-no-topidle-segunda-entrega-da-268).

### Como atualizar o catálogo

1. Editar `server/assets/catalog.json` e incrementar `version`.
2. `cd server && cargo test --locked` (o teste do catálogo embutido rejeita dados inválidos).
3. Abrir PR. Após o merge, o deploy normal do servidor publica a nova versão.

---

## 3. Validação automatizada

Executado localmente com Rust `1.100.1` e PostgreSQL `17.12-alpine` em container (`127.0.0.1:54367`):

| Comando (`server/`) | Resultado |
| --- | --- |
| `cargo fmt --check` | Passou |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `TEST_DATABASE_URL=... CI_REQUIRE_POSTGRES=1 cargo test --locked` | Passou: 38 testes unitários e 14 de integração |

Cobertura nova:

- **Testes unitários (`catalog::tests`):** catálogo embutido válido; formato serializado; `ETag` estável e sensível ao conteúdo; rejeição de URLs `http://`, `file://`, `javascript:`, com credenciais, sem esquema ou com espaços; `tested_at` incoerente com o status; status e datas inválidos; `notes` vazia em jogo testado; `id`/`topidle_slug` inválidos ou duplicados; texto vazio, longo demais ou com caracteres de controle; lista vazia; `version` inválida; campos desconhecidos ou ausentes; JSON malformado.
- **`web::api::tests`:** comparação fraca do `If-None-Match`, listas, cabeçalhos repetidos e `*`.
- **Integração HTTP real (`catalog_is_public_json_and_revalidates_with_etag`):** `GET` sem autenticação responde `200`, `application/json`, `ETag` e `Cache-Control: public, max-age=300` com os cabeçalhos de segurança; o formato de cada jogo é conferido; `If-None-Match` com o mesmo `ETag` (forte, fraco ou em lista) responde `304` sem corpo; um `ETag` antigo recebe o catálogo completo; `POST` responde `405`.

---

## 4. Roteiro manual pendente (após o deploy na VPS)

Não foi executado nesta entrega porque depende do deploy em produção, que está fora do escopo:

```sh
BASE="https://idlehub.<dominio>"
curl -sSI "$BASE/api/v1/catalog"            # 200, content-type application/json, etag, cache-control public, max-age=300
ETAG="$(curl -sSI "$BASE/api/v1/catalog" | awk -F': ' 'tolower($1)=="etag"{print $2}' | tr -d '\r')"
curl -sS -o /dev/null -w '%{http_code}\n' -H "If-None-Match: $ETAG" "$BASE/api/v1/catalog"   # 304
curl -sS "$BASE/api/v1/catalog" | python3 -m json.tool   # version e games conforme server/assets/catalog.json
```

Também é preciso confirmar que o proxy reverso Nginx repassa `ETag` e `If-None-Match`. Se o `gzip` global da VPS comprimir `application/json`, o Nginx converte o `ETag` em `W/"..."`. O servidor compara `If-None-Match` de forma fraca, então o `304` continua valendo.

---

## 5. Validação integrada (15/12/2026)

**SHA base:** `e70be5b` (`main`). O servidor não foi alterado nesta rodada.

### 5.1 Servidor local (roteiro da seção 4)

Servidor compilado com `cargo build --locked` e iniciado em `127.0.0.1:3917` contra um PostgreSQL `17.12-alpine` descartável em container (`127.0.0.1:54381`, removido ao final). Os comandos da seção 4 foram executados com `BASE=http://127.0.0.1:3917`:

| Verificação | Resultado |
| --- | --- |
| `curl -sSI "$BASE/api/v1/catalog"` | `200 OK`, `content-type: application/json`, `etag: "6d3b7c81…7b6843"`, `cache-control: public, max-age=300`, `content-length: 804`, com `nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: same-origin` e CSP |
| `If-None-Match` com o mesmo `ETag` | `304`, corpo vazio |
| `If-None-Match: W/"<etag>"` (forma que o `gzip` do Nginx produz) | `304`, corpo vazio |
| `If-None-Match` com `ETag` antigo | `200`, 804 bytes |
| `POST /api/v1/catalog` | `405` |
| SHA-256 do corpo recebido | Igual ao `ETag` (`6d3b7c81912244e77aa452b9a54b3c224ad71e82870084c3edcb7124717b6843`) |
| Corpo × `server/assets/catalog.json` | JSON idêntico: `version` `2026-12-15.1`, `evolve-idle` e `trimps` `compativel`, `topidle_slug: null` |

Como não houve mudança em `server/`, `cargo fmt`, Clippy e os testes com PostgreSQL não foram repetidos aqui. Eles rodam no CI do PR.

### 5.2 Versão pública (somente leitura)

O endereço do produto está configurado na variável `IDLE_HUB_PUBLIC_BASE_URL` do ambiente `production` do repositório (`https://idlehub.luisgosampaio.com`). Só foram feitas requisições `GET`:

| Requisição | Resultado |
| --- | --- |
| `GET /healthz` | `200`, `{"status":"ok","database":"ok","version":"0.1.0","git_sha":"782f34136dbfdd6fe2098314628e2620f5f14722"}` |
| `GET /api/v1/catalog` | `404` (Nginx) |

O último deploy de produção (workflow **Deploy Server (VPS)**, 15/12/2026 02:31 UTC) publicou `782f341`, anterior a `ed482b5`, que adicionou o endpoint. O `404` é esperado e não indica regressão.

### 5.3 Depende de deploy

O roteiro da seção 4 contra a VPS (`200` + `ETag`, `304` atravessando o Nginx e conteúdo igual a `server/assets/catalog.json`) continua pendente até um novo deploy da `main`, que está fora do escopo desta tarefa. O comportamento com `W/"…"`, o caso do `gzip` do Nginx, já foi confirmado no servidor local.
