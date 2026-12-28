# Provider notes

What each supported model provider does and does not report, as it affects
Ylva's behavior. For configuration see [configuration](./configuration.md);
for the implemented features see [features](./features.md).

## Integration and model quality

Keep these three things apart:

- **Integration behavior:** what Ylva implements per provider (authentication,
  streaming, tool calls, usage reporting), described in the sections below.
  Provider APIs can change; integrations are best-effort.
- **Observed limitations:** known gaps, such as the unverified live behavior of
  Copilot noted below.
- **Model quality:** not guaranteed or measured. Ylva designates no primary
  provider, claims no compatibility with "most" models, and keeps no results
  catalogue. The maintainer's experience is anecdotal: frontier models via
  OpenRouter worked well; small local Ollama models worked with lower-quality
  results.

## Chat Completions streaming

A delta can contain both display text or reasoning and tool-call fragments.
Ylva emits the selected display fragment first and preserves every usable tool
fragment in wire order. Alternative display fields retain their existing
precedence; EdenAI's reasoning-item summaries remain a fallback when no
standard event is present.

## Output limit support

| Provider | Request field | Catalog maximum source |
|---|---|---|
| OpenRouter, EdenAI, generic chat completions | `max_tokens` | OpenRouter `top_provider.max_completion_tokens`; EdenAI `max_output_tokens`; generic catalogs: none |
| Copilot chat completions | `max_completion_tokens` | `capabilities.limits.max_output_tokens` |
| Copilot / OpenAI Responses API | `max_output_tokens` | as above |
| Ollama (OpenAI endpoint) | `max_tokens` | none |

- EdenAI reserves credit for the model's full output ceiling when no limit is sent
  and answers HTTP 402 ("Set max_tokens to N or less") when the balance is too low;
  setting `max_output_tokens` avoids that.
- Rules of thumb for values: see
  [Output limit](./configuration.md#output-limit-max_output_tokens).

## Usage and cost reporting

Ylva totals only costs that the provider itself reports in a response (see
[model usage costs](./features.md#model-usage-costs)). It never computes a cost
from a price table. Prices shown in the `/models` picker (see
[catalog prices](#catalog-prices)) are display-only and never enter the cost total.

| Provider | Tokens in final stream frame | Cost reported per request | Counted in the cost total |
| --- | --- | --- | --- |
| OpenRouter | yes | yes: `usage.cost`, in USD | yes |
| EdenAI | yes | yes: top-level `cost`, in USD | yes |
| Copilot | yes | yes: `usage.copilot_usage.total_nano_aiu`, in AI credits (`AIC`) | yes |
| Ollama (local) | yes | no | no |
| Ollama-Cloud | yes | no | no |
| Plain OpenAI-compatible | yes | no (not part of the OpenAI Chat Completions protocol) | no |

The run report (`YLVA_RUN_REPORT_PATH`) additionally reads provider-reported
output tokens (`usage.completion_tokens`, or `output_tokens` for Responses) and
reasoning tokens (`completion_tokens_details.reasoning_tokens`, or
`output_tokens_details.reasoning_tokens`). Providers that omit a field leave it
`null`; per-provider presence of these two fields has not been verified against
live endpoints.

The exit `Tokens:` line (see [model usage tokens](./features.md#model-usage-tokens))
totals provider-reported input and output tokens and, when present, cached input
tokens: `usage.prompt_tokens_details.cached_tokens` (Chat Completions)
or `input_tokens_details.cached_tokens` (Responses). Both are standard OpenAI
fields read by the shared transport, so no provider needs its own parser.
Verified against live traffic: OpenRouter (Chat Completions,
`usage.prompt_tokens_details.cached_tokens`), EdenAI (Chat Completions, same field,
`null` siblings ignored) and Copilot (Responses,
`response.usage.input_tokens_details.cached_tokens` in the final event) all
report it. OpenRouter and Copilot also report `cache_write_tokens`, which is not
counted. Ollama has not been verified; providers that omit the field
simply show no cached part.

### OpenRouter

- The cost is part of the usage-only SSE frame and is read by the provider's
  own parser; see
  [model usage cost ledger](./implementation-notes.md#model-usage-cost-ledger).
- The currency is always USD.
- Every chat and model-listing request carries OpenRouter app attribution
  headers so Ylva shows up on OpenRouter (see
  <https://openrouter.ai/docs/app-attribution>): `HTTP-Referer:
  https://github.com/manuel-koch/ylva`, `X-OpenRouter-Title: Ylva` and
  `X-OpenRouter-Categories: cli-agent,personal-agent`. They are always sent
  and cannot be disabled; they identify the application only and contain no
  user data or secrets. No other provider sends them.
- Chat Completions and Responses requests carry the root Ylva session UUID as
  the top-level body field `session_id` when known. Root, subagent, title and
  compaction requests for one root conversation share that UUID; `/clear`
  starts a new one. OpenRouter groups them in
  [Logs → Sessions](https://openrouter.ai/logs?tab=sessions), not in the
  Activity/API-key overviews, which group by Model, API Key or Creator.
- `session_id` also activates OpenRouter sticky routing on any successful request, replacing
  message-derived routing keys and potentially improving prompt-cache reuse. Router models can
  additionally reuse their resolved model on a best-effort basis. OpenRouter does not forward the
  raw UUID upstream, but depending on the provider/model it can forward a hash derived from the
  account and session ID for session affinity or prompt-cache keys. The UUID is random, contains no
  user data and is below OpenRouter's 256-character limit. See
  [OpenRouter prompt caching](https://openrouter.ai/docs/guides/best-practices/prompt-caching#using-session_id-for-sticky-sessions).
- Bursts of parallel requests (root, subagents, title generation) can make
  OpenRouter answer `429` with `limit_source: openrouter_admission_control`
  ("could not verify available credits in time") and a `Retry-After` header
  (about 10 s), even with sufficient credits. Ylva honors the header (the body
  copy is ignored), pauses all requests of the connection for that delay, and
  adds jitter. For Ylva's general retry policy, see
  [HTTP retries](./features.md#http-retries).

### EdenAI

- Chat and model listing use EdenAI's OpenAI-compatible API at
  `https://api.edenai.run/v3` (Ylva derives `/v3` from the configured origin).
  `GET /v3/models` is public; the key is needed for chat.
- The cost is the top-level `cost` of a response; with `include_usage` the
  final usage frame of a stream carries it (`usage.cost` is accepted too). The
  currency is USD. EdenAI bills the provider price plus a 5.5 % platform fee;
  whether the reported `cost` already includes that fee is unverified, and
  Ylva shows the reported value as-is. The parsers follow the public docs and
  have not been checked against a live account.
- EdenAI has no application-attribution feature. Every chat and model-listing
  request carries the tag header `X-EdenAI-Tags: app=ylva,version=<version>`,
  which only labels the user's own usage in their EdenAI dashboard and does
  not advertise Ylva. It is always sent, contains no user data, and no other
  provider sends it.
- Chat requests carry the root Ylva conversation id as the body field `session_id`
  (when known), shared with subagent, title and compaction requests.
  EdenAI uses it as the sticky-routing key so requests for unprefixed model
  names stay on the provider holding the prompt cache; it is never forwarded to
  the provider. Models addressed as `provider/model` are pinned already.
- Model discovery keeps entries that output text and do not explicitly lack
  function calling (alias entries such as the default `openai/gpt-latest` are
  kept), and reads `context_length`, `max_output_tokens` and `capabilities.input_modalities`.
  The output maximum is unknown if missing, null, not a positive integer, or too large
  to represent safely. Reasoning capability comes from `capabilities.supports_reasoning`,
  and effort lists and defaults from top-level `reasoning`. The legacy nested
  `capabilities.reasoning` is used only when top-level `reasoning` is absent, not null.
  Explicit effort uses top-level `reasoning_effort` on Chat Completions; omission
  uses the provider default and sends no effort field. `disable` and `none` are distinct.
- EdenAI gateway-valid values come from its public OpenAPI schema, not a model-family
  compatibility table. For advertised choices, unverified overrides, validation and warning
  behavior, see [reasoning validation](./configuration.md#reasoning-validation).
- Gateway validation does not prove upstream acceptance or that a model honors the effort.
  Parameter rejections keep backend details and the selected model/effort; Ylva does not retry
  with a different effort. Higher effort does not guarantee readable thinking. EdenAI's Chat
  Completions reference documents a generic `thinking` request object but does not specify a
  reasoning-summary request field (checked 2026-11-01). When returned, non-empty
  `reasoning_items[].summary[].text` fragments are rendered as thinking;
  empty summaries and encrypted-only reasoning are ignored. Empty summaries observed on a
  deployment may be deployment-specific, and readable summaries are not guaranteed. Hidden or
  encrypted reasoning is never displayed as prose.
- The API allows 10 requests per second per account, shared across keys.

### Copilot

- Chat and model listing use the OpenAI-compatible API at the base URL the token exchange returns
  (fallback `https://api.githubcopilot.com`). Ylva reads `usage.copilot_usage.total_nano_aiu` from
  the final usage frame. For Ylva's reported cost unit and accounting details, see
  [model usage costs](./features.md#model-usage-costs) and
  [GitHub's billing documentation](https://docs.github.com/en/copilot/concepts/billing-and-usage/individuals/billing).
  The field comes from GitHub's own clients' source; it has not been confirmed against a live
  account, and a frame without it simply records no cost.
- Authentication is the device flow with a long-lived GitHub OAuth token
  (`ghu_…`) that has no refresh token and is revoked after a year of
  inactivity. It is exchanged for a session token (about 25–30 minutes) held
  in memory and refreshed five minutes before expiry. Personal access tokens
  cannot be exchanged and are rejected.
- Distribution decision (2026-10-23, public-release review): the integration is
  retained, with this risk disclosed in the README. Evidence: GitHub's terms
  route non-Business/Enterprise users to Section J (AI Features) of the
  [GitHub Terms of Service][github-terms], whose API terms (Section H) allow
  suspension for abuse or excessive requests at GitHub's discretion. No
  explicit permission or prohibition for third-party clients reusing the VS Code
  identity was found; other clients doing the same are precedent, not
  permission. GitHub has not endorsed this integration.
- Risk: the API is undocumented and uses the *VS Code Copilot Chat* client id and
  editor headers, which Ylva hardcodes. It can change without notice, and using
  another application's identity may conflict with GitHub's terms; excessive
  request rates can get Copilot access suspended. Ylva therefore spaces
  outbound Copilot requests (chat and model listing, per connection) at least
  2 s apart; the interval is fixed and not configurable. HTTP retries inside
  one chat request are not spaced.
- `X-Initiator` is undocumented. Ylva sends `user` when the last message is
  one the user wrote and `agent` for tool-result and other system-driven
  continuations, the rule VS Code Copilot Chat, Zed and LiteLLM follow. Its
  effect on billing is unverified. Compaction summary
  requests end with an implicit user message and are sent as `agent`.
- Each `/models` entry lists its `supported_endpoints`. Models that list
  `/responses` but not `/chat/completions` (the `gpt-5.x`/`gpt-6.x`, `grok`
  and `codex` families) fail on `/chat/completions` with HTTP 400
  `unsupported_api_for_model`, so Ylva sends them to the Responses API
  (`/responses`, `store: false`, `reasoning.effort` plus a reasoning summary)
  and every other model to `/chat/completions`. Reasoning items are not
  carried between requests. `/models` hides non-chat `capabilities.type`
  entries and models serving neither endpoint. Selectable reasoning efforts come from each model's
  `capabilities.supports.reasoning_effort` list (absent for models without
  reasoning), the input size from `capabilities.limits.max_prompt_tokens`
  (else `max_context_window_tokens`) and image or PDF input from
  `capabilities.supports.vision` plus `limits.vision.supported_media_types`.
  Streaming, tool calls, the reasoning request field and the Responses API
  event shapes and `store: false` have not been smoke-tested against the live
  service by the implementer; a captured Responses stream carries the cost as
  a top-level `copilot_usage` on the `response.completed` event.

### Ollama and Ollama-Cloud

- Chat responses carry token counts only (`prompt_tokens`, `completion_tokens`,
  `prompt_tokens_details.cached_tokens`) and, on the native API, durations. No
  request option enables a cost field.
- Ollama-Cloud prices usage in USD per model and token class (input, cached
  input, output per million tokens; some models have off-peak rates). The
  rates are published as an HTML table on <https://ollama.com/pricing>, not as
  an API.
- Cost is available only at account level: `GET /api/usage` (usage in USD,
  optionally per model; recent usage may lag) and `GET /api/balance`
  (remaining credits; 10 requests per minute).
- Decision: Ylva does not derive a cost for Ollama. A price table would be
  brittle (rates and off-peak windows change), and the account-level APIs
  include usage from other clients, so neither is a provider-reported
  per-request cost.

## Catalog prices

The `/models` picker shows `price: input/output $ per 1M` (USD per million
tokens; `AIC per 1M` for Copilot's AI credits, which are never converted to
USD) when the provider's own model catalog advertises prices. Free models
(`0`) show `price: free`; unknown prices show nothing. Ylva normalizes the
catalog values to per million tokens and ignores other price keys.

| Provider | Source | Notes |
| --- | --- | --- |
| OpenRouter | `pricing.prompt`, `completion`, `input_cache_read`, `input_cache_write` (strings) | Negative values (variable-priced routers such as `openrouter/auto`) and malformed values count as unknown |
| EdenAI | `pricing.input_cost_per_token`, `output_cost_per_token`, `cache_read_input_token_cost`, `cache_creation_input_token_cost` | Effective `pricing` is preferred over `list_pricing` (they differ when `discount` is set); tier and variant keys are ignored; the 5.5 % platform fee is not included |
| Copilot | `billing.token_prices` (see [Copilot billing][copilot-billing]): `default` (`input_price`, `output_price`, `cache_read_price` or `cache_price`, `cache_write_price`; AI credits per `batch_size` tokens) | Only returned for `x-github-api-version` `2026-06-01` or newer (Ylva sends `2026-08-01`; older versions return `billing.multiplier`, unknown versions are rejected with HTTP 400). `batch_size` 0 (models included in the plan) counts as unknown; a `long_context` tier that differs from `default` is kept as long-context prices; the token thresholds are ignored, so Ylva does not say where "long" begins |
| Ollama, Ollama-Cloud, plain OpenAI-compatible | none | Catalogs carry no prices |

Prices are per token and exclude the extra reasoning tokens a higher effort
produces, so they are not bound to the selected effort.

[copilot-billing]: https://docs.github.com/en/copilot/concepts/billing-and-usage/individuals/billing
[github-terms]: https://docs.github.com/en/site-policy/github-terms/github-terms-of-service
