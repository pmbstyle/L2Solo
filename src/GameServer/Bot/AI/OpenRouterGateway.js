const OPENROUTER_URL = 'https://openrouter.ai/api/v1/chat/completions';
const LangfuseTracing = invoke('GameServer/Bot/AI/LangfuseTracing');
const DialogueProtocol = require('./BotDialogueProtocol');
const { CLIENT_VISIBILITY_RADIUS } = invoke('GameServer/World/WorldConstants');
const REASONING_EFFORTS = new Set(['off', 'low', 'medium', 'high']);
const COMPLETION_LIMIT_PARAMS = new Set(['max_tokens', 'max_completion_tokens']);

const DEFAULTS = Object.freeze({
    enabled: false,
    apiKey: '',
    apiUrl: OPENROUTER_URL,
    model: '',
    partyRouterModel: '',
    temperature: null,
    reasoningEffort: 'off',
    completionLimitParam: 'max_completion_tokens',
    strictSchema: false,
    providerOrder: Object.freeze([]),
    providerSort: '',
    allowFallbacks: true,
    requireParameters: true,
    maxConcurrentRequests: 32,
    debug: false,

    // Runtime safety policy. These are deliberately not user-facing config
    // knobs; callers may override them explicitly for focused tests/workflows.
    maxTokens: 320,
    timeoutMs: 3500,
    visibilityRadius: CLIENT_VISIBILITY_RADIUS,
    circuitBreakerFailureThreshold: 3,
    circuitBreakerOpenMs: 30000
});

let transport = null;
let requestSequence = 0;
const circuits = new Map();

const metrics = {
    total: 0,
    success: 0,
    fallback: 0,
    timeout: 0,
    providerError: 0,
    schemaError: 0,
    outputTruncated: 0,
    disabled: 0,
    missingApiKey: 0,
    circuitOpen: 0,
    totalLatencyMs: 0,
    last: null
};

function bool(value, fallback = false) {
    if (value === undefined || value === null || value === '') return fallback;
    if (typeof value === 'boolean') return value;
    return ['1', 'true', 'yes', 'on'].includes(String(value).toLowerCase());
}

function num(value, fallback) {
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function optionalNum(value, fallback = null) {
    if (value === undefined) return fallback;
    if (value === null || String(value).trim() === '') return null;
    const parsed = Number(value);
    return Number.isFinite(parsed) ? parsed : fallback;
}

function completionLimitParam(value, fallback = DEFAULTS.completionLimitParam) {
    const normalized = String(value || '').trim();
    return COMPLETION_LIMIT_PARAMS.has(normalized) ? normalized : fallback;
}

function stringList(value, fallback = []) {
    if (value === undefined || value === null || value === '') return [...fallback];
    const values = Array.isArray(value) ? value : String(value).split(',');
    return values.map((entry) => String(entry).trim()).filter(Boolean);
}

function reasoningEffort(value, fallback = DEFAULTS.reasoningEffort) {
    const normalized = String(value || fallback).trim().toLowerCase();
    return REASONING_EFFORTS.has(normalized) ? normalized : fallback;
}

function providerForUrl(value) {
    const url = String(value || '').trim().replace(/\/+$/, '');
    const openRouterUrl = OPENROUTER_URL.replace(/\/+$/, '');
    return url && url === openRouterUrl ? 'openrouter' : 'openai-compatible';
}

function hasSection(value) {
    return value && typeof value === 'object' && !Array.isArray(value);
}

function config(overrides = {}) {
    const customOptions = hasSection(options.default.AI) ? options.default.AI : null;
    const optn = customOptions || options.default.OpenRouter || {};
    const legacyConfig = !customOptions;
    const apiUrl = String(
        process.env.L2NODE_AI_API_URL ||
        (legacyConfig ? process.env.OPENROUTER_API_URL : '') ||
        optn.apiUrl ||
        (legacyConfig ? OPENROUTER_URL : '') ||
        ''
    ).trim();
    const apiKey = String(
        (legacyConfig ? process.env.OPENROUTER_API_KEY : process.env.L2NODE_AI_API_KEY) ||
        optn.apiKey ||
        DEFAULTS.apiKey
    );
    const model = (legacyConfig ? process.env.OPENROUTER_MODEL : process.env.L2NODE_AI_MODEL) ||
        optn.model ||
        DEFAULTS.model;
    const providerCompletionLimitParam = legacyConfig
        ? DEFAULTS.completionLimitParam
        : 'max_tokens';
    const source = {
        ...DEFAULTS,
        enabled: bool(optn.enabled, DEFAULTS.enabled),
        apiKey,
        apiUrl,
        model,
        partyRouterModel: (legacyConfig
            ? process.env.OPENROUTER_PARTY_ROUTER_MODEL
            : process.env.L2NODE_AI_PARTY_ROUTER_MODEL) || optn.partyRouterModel ||
            model,
        temperature: optionalNum(optn.temperature, DEFAULTS.temperature),
        reasoningEffort: reasoningEffort(
            optn.reasoningEffort,
            DEFAULTS.reasoningEffort
        ),
        completionLimitParam: completionLimitParam(
            optn.completionLimitParam,
            providerCompletionLimitParam
        ),
        strictSchema: bool(optn.strictSchema, DEFAULTS.strictSchema),
        providerOrder: stringList(optn.providerOrder, DEFAULTS.providerOrder),
        providerSort: String(optn.providerSort || DEFAULTS.providerSort).trim(),
        allowFallbacks: bool(optn.allowFallbacks, DEFAULTS.allowFallbacks),
        requireParameters: bool(optn.requireParameters, DEFAULTS.requireParameters),
        maxConcurrentRequests: Math.max(1, Math.floor(num(
            optn.maxConcurrentRequests,
            DEFAULTS.maxConcurrentRequests
        ))),
        debug: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) && bool(optn.debug, DEFAULTS.debug)
    };

    return {
        ...source,
        ...overrides,
        enabled: bool(overrides.enabled, source.enabled),
        apiKey: overrides.apiKey !== undefined ? String(overrides.apiKey || '') : source.apiKey,
        apiUrl: String(overrides.apiUrl !== undefined ? overrides.apiUrl || '' : source.apiUrl || '').trim(),
        provider: overrides.provider || providerForUrl(
            overrides.apiUrl !== undefined ? overrides.apiUrl : source.apiUrl
        ),
        model: overrides.model || source.model,
        partyRouterModel: overrides.partyRouterModel !== undefined
            ? String(overrides.partyRouterModel || '')
            : String(source.partyRouterModel || ''),
        temperature: overrides.temperature !== undefined
            ? optionalNum(overrides.temperature, source.temperature)
            : source.temperature,
        reasoningEffort: reasoningEffort(overrides.reasoningEffort, source.reasoningEffort),
        completionLimitParam: completionLimitParam(
            overrides.completionLimitParam,
            source.completionLimitParam
        ),
        strictSchema: bool(overrides.strictSchema, source.strictSchema),
        providerOrder: stringList(overrides.providerOrder, source.providerOrder),
        providerSort: overrides.providerSort !== undefined
            ? String(overrides.providerSort || '').trim()
            : source.providerSort,
        allowFallbacks: bool(overrides.allowFallbacks, source.allowFallbacks),
        requireParameters: bool(overrides.requireParameters, source.requireParameters),
        maxConcurrentRequests: Math.max(1, Math.floor(num(
            overrides.maxConcurrentRequests,
            source.maxConcurrentRequests
        ))),
        maxTokens: num(overrides.maxTokens, source.maxTokens),
        timeoutMs: num(overrides.timeoutMs, source.timeoutMs),
        visibilityRadius: Math.max(1, num(overrides.visibilityRadius, source.visibilityRadius)),
        circuitBreakerFailureThreshold: Math.max(
            1,
            num(overrides.circuitBreakerFailureThreshold, source.circuitBreakerFailureThreshold)
        ),
        circuitBreakerOpenMs: Math.max(0, num(overrides.circuitBreakerOpenMs, source.circuitBreakerOpenMs)),
        debug: (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) && bool(overrides.debug, source.debug)
    };
}

function requestId(value) {
    if (value) return String(value).slice(0, 128);
    requestSequence += 1;
    return `or-${Date.now()}-${requestSequence}`;
}

function sessionId(value) {
    if (!value) return null;
    return String(value).slice(0, 256);
}

function supportsTemperature(cfg) {
    return Number.isFinite(cfg.temperature);
}

function nullableSchema(schema) {
    if (!schema || typeof schema !== 'object' || Array.isArray(schema)) return schema;
    const result = { ...schema };
    if (Array.isArray(result.type)) {
        if (!result.type.includes('null')) result.type = [...result.type, 'null'];
    } else if (result.type) {
        result.type = [result.type, 'null'];
    } else if (Array.isArray(result.anyOf)) {
        result.anyOf = [...result.anyOf, { type: 'null' }];
    } else {
        return { anyOf: [result, { type: 'null' }] };
    }
    if (Array.isArray(result.enum) && !result.enum.includes(null)) {
        result.enum = [...result.enum, null];
    }
    return result;
}

function openAiStrictSchema(schema) {
    if (!schema || typeof schema !== 'object' || Array.isArray(schema)) return schema;
    const result = { ...schema };

    ['anyOf', 'oneOf', 'allOf'].forEach((keyword) => {
        if (Array.isArray(result[keyword])) {
            result[keyword] = result[keyword].map((entry) => openAiStrictSchema(entry));
        }
    });
    if (result.items) result.items = openAiStrictSchema(result.items);

    if (result.properties && typeof result.properties === 'object') {
        const originalRequired = new Set(Array.isArray(result.required) ? result.required : []);
        result.properties = Object.fromEntries(Object.entries(result.properties).map(([key, property]) => {
            const transformed = openAiStrictSchema(property);
            return [key, originalRequired.has(key) ? transformed : nullableSchema(transformed)];
        }));
        result.required = Object.keys(result.properties);
        result.additionalProperties = false;
    }

    return result;
}

function responseSchemaForConfig(responseSchema, cfg) {
    if (!responseSchema?.schema || cfg.strictSchema !== true) return responseSchema;
    return {
        ...responseSchema,
        schema: openAiStrictSchema(responseSchema.schema)
    };
}

function providerOptions(cfg, extra = {}) {
    const provider = {};
    if (cfg.providerOrder.length > 0) provider.order = cfg.providerOrder;
    if (cfg.providerSort) provider.sort = cfg.providerSort;
    provider.allow_fallbacks = cfg.allowFallbacks;
    provider.require_parameters = cfg.requireParameters;
    return { ...provider, ...(extra || {}) };
}

function isConfigured(cfg = config()) {
    if (cfg?.enabled !== true || !String(cfg.apiUrl || '').trim() || !String(cfg.model || '').trim()) return false;
    return cfg.provider !== 'openrouter' || !!String(cfg.apiKey || '').trim();
}

function circuitState(key = 'default') {
    if (!circuits.has(key)) circuits.set(key, { failureStreak: 0, openedAt: 0 });
    return circuits.get(key);
}

function circuitIsOpen(cfg, key = 'default', now = Date.now()) {
    const state = circuitState(key);
    if (!state.openedAt) return false;
    if (now - state.openedAt >= cfg.circuitBreakerOpenMs) {
        state.openedAt = 0;
        state.failureStreak = 0;
        return false;
    }
    return true;
}

function recordMetric(outcome, latencyMs, meta = {}) {
    if (!(invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true)) return;
    metrics.total += 1;
    if (outcome === 'success') metrics.success += 1;
    else metrics.fallback += 1;
    if (outcome === 'timeout') metrics.timeout += 1;
    if (outcome === 'provider_error') metrics.providerError += 1;
    if (outcome === 'schema_error') metrics.schemaError += 1;
    if (outcome === 'output_truncated') metrics.outputTruncated += 1;
    if (outcome === 'disabled') metrics.disabled += 1;
    if (outcome === 'missing_api_key') metrics.missingApiKey += 1;
    if (outcome === 'circuit_open') metrics.circuitOpen += 1;
    metrics.totalLatencyMs += Number(latencyMs || 0);
    metrics.last = {
        outcome,
        latencyMs: Number(latencyMs || 0),
        requestId: meta.requestId || null,
        model: meta.model || null,
        at: Date.now()
    };
}

function telemetry(request, cfg, outcome, startedAt, extra = {}) {
    return {
        requestId: request.requestId,
        sessionId: request.sessionId || null,
        circuitKey: request.circuitKey,
        model: cfg.model,
        outcome,
        ...((invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true)
            ? { latencyMs: Date.now() - startedAt, rawContent: extra.rawContent || null,
                initialRawContent: extra.initialRawContent || null } : {}),
        status: extra.status || null,
        usage: extra.usage || null,
        finishReason: extra.finishReason || null,
        providerRequestId: extra.providerRequestId || null,
        responsePreview: extra.responsePreview || null,
        attempts: Number(extra.attempts || 1),
        repairTriggered: extra.repairTriggered === true,
        repairType: extra.repairType || null,
        initialOutcome: extra.initialOutcome || null,
        initialFinishReason: extra.initialFinishReason || null
    };
}

function shouldRepairSchema(spec, result) {
    return spec.repairSchema === true &&
        spec.responseSchema?.schema &&
        result?.reason === 'schema_error' &&
        spec.schemaRepairAttempt !== true;
}

function shouldRecoverTruncation(spec, result) {
    return spec.repairSchema === true &&
        spec.responseSchema?.schema &&
        result?.reason === 'output_truncated' &&
        spec.schemaRepairAttempt !== true;
}

function recoveryMessages(spec, result) {
    const messages = Array.isArray(spec.messages) ? [...spec.messages] : [];
    const instruction = [
        'The previous structured response could not be used.',
        `Failure: ${String(result?.telemetry?.responsePreview || result?.reason || 'invalid_response').slice(0, 240)}.`,
        'Re-evaluate the original request and return one complete JSON object matching the required schema.',
        'Do not continue or quote the partial response.'
    ].join(' ');
    if (messages[0]?.role === 'system') {
        messages[0] = { ...messages[0], content: messages[0].content + '\n' + instruction };
    } else {
        messages.unshift({ role: 'system', content: instruction });
    }
    return messages;
}

function completionLimit(cfg, request = {}) {
    const configured = request.maxCompletionTokens !== undefined
        ? request.maxCompletionTokens
        : request.interactive === true
            ? null
            : cfg.maxTokens;
    const value = Number(configured);
    return Number.isFinite(value) && value > 0 ? Math.floor(value) : null;
}

function repairConfig(spec) {
    const source = config(spec.config || {});
    const current = completionLimit(source, spec);
    if (current === null) {
        return { ...(spec.config || {}) };
    }
    const rescue = Math.max(2048, current * 2);
    return {
        ...(spec.config || {}),
        maxTokens: rescue
    };
}

function combinedUsage(first, second) {
    if (!first && !second) return null;
    const left = first || {};
    const right = second || {};
    const sum = (key) => Number(left[key] || 0) + Number(right[key] || 0);
    const knownCost = value => value?.cost != null && Number.isFinite(Number(value.cost));
    const cost = (!first || knownCost(first)) && (!second || knownCost(second))
        ? Number(left.cost || 0) + Number(right.cost || 0)
        : null;
    return {
        promptTokens: sum('promptTokens'),
        completionTokens: sum('completionTokens'),
        reasoningTokens: sum('reasoningTokens'),
        visibleCompletionTokens: sum('visibleCompletionTokens'),
        totalTokens: sum('totalTokens'),
        cachedPromptTokens: sum('cachedPromptTokens'),
        cacheWriteTokens: sum('cacheWriteTokens'),
        cost
    };
}

function repairedResult(initial, repaired, repairType = 'schema') {
    const telemetry = repaired?.telemetry || {};
    const usage = combinedUsage(initial?.usage, repaired?.usage);
    return {
        ...repaired,
        usage,
        accountedPromptTokens: Number(initial?.accountedPromptTokens || 0) + Number(repaired?.accountedPromptTokens || 0),
        telemetry: {
            ...telemetry,
            usage,
            attempts: 2,
            repairTriggered: true,
            repairType,
            initialOutcome: initial?.reason || null,
            ...((invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true)
                ? { initialRawContent: initial?.telemetry?.rawContent || null } : {}),
            initialFinishReason: initial?.telemetry?.finishReason || null,
            initialUsage: initial?.usage || null
        }
    };
}

function repairRequest(spec, result) {
    const next = { ...spec, messages: recoveryMessages(spec, result), config: repairConfig(spec),
        schemaRepairAttempt: true, circuitBreaker: false };
    if (Number.isFinite(spec.maxTotalCompletionTokens)) {
        const remaining = spec.maxTotalCompletionTokens - Number(result?.usage?.completionTokens || 0);
        if (remaining < 128) return null;
        next.maxCompletionTokens = Math.min(remaining, Math.max(2048, Number(spec.maxCompletionTokens || 0) * 2));
    }
    if (Number.isFinite(spec.maxTotalPromptTokens)) {
        const spent = result?.accountedPromptTokens ?? (result?.usage?.promptTokens || estimateRequestPrompt(spec));
        next.maxTotalPromptTokens = Math.max(0, spec.maxTotalPromptTokens - spent);
        const limit = Math.min(next.maxTotalPromptTokens, Number.isFinite(spec.maxPromptTokens) ? spec.maxPromptTokens : Infinity);
        if (estimateRequestPrompt(next) > limit) return null;
    }
    return next;
}

function estimateRequestPrompt(spec) {
    return DialogueProtocol.requestSize(spec.messages || [], responseSchemaForConfig(spec.responseSchema, config(spec.config || {})));
}

function complete(request, cfg, outcome, startedAt, extra = {}) {
    const meta = telemetry(request, cfg, outcome, startedAt, extra);
    recordMetric(outcome, meta.latencyMs, meta);
    if (typeof request.onTelemetry === 'function') {
        try {
            request.onTelemetry(meta);
        } catch (err) {
            if (cfg.debug) utils.infoWarn('OpenRouter', 'telemetry callback failed: %s', err.message);
        }
    }

    return {
        ok: outcome === 'success',
        reason: outcome,
        data: extra.data || null,
        usage: extra.usage || null,
        // Keep estimates separate from provider usage; unknown usage still
        // consumes admission budget, including every repair attempt.
        accountedPromptTokens: Number(extra.usage?.promptTokens || request.promptEstimate || 0),
        telemetry: meta,
        status: extra.status || null
    };
}

function markFailure(cfg, key = 'default') {
    const state = circuitState(key);
    state.failureStreak += 1;
    if (state.failureStreak >= cfg.circuitBreakerFailureThreshold) {
        state.openedAt = Date.now();
    }
}

function markSuccess(key = 'default') {
    const state = circuitState(key);
    state.failureStreak = 0;
    state.openedAt = 0;
}

function normalizeUsage(usage) {
    if (!usage || typeof usage !== 'object') return null;
    const completionTokens = Number(usage.completion_tokens || usage.completionTokens || 0);
    const reasoningTokens = Number(
        usage.completion_tokens_details?.reasoning_tokens ??
        usage.completionTokensDetails?.reasoningTokens ??
        usage.reasoning_tokens ??
        usage.reasoningTokens ??
        0
    );
    return {
        promptTokens: Number(usage.prompt_tokens || 0),
        completionTokens,
        reasoningTokens: Math.max(0, reasoningTokens),
        visibleCompletionTokens: Math.max(0, completionTokens - Math.max(0, reasoningTokens)),
        totalTokens: Number(usage.total_tokens || 0),
        cachedPromptTokens: Number(usage.prompt_tokens_details?.cached_tokens || 0),
        cacheWriteTokens: Number(usage.prompt_tokens_details?.cache_write_tokens || 0),
        cost: usage.cost != null && Number.isFinite(Number(usage.cost)) ? Number(usage.cost) : null
    };
}

function parseContent(content) {
    if (content && typeof content === 'object') return content;
    if (typeof content !== 'string' || !content.trim()) return null;
    return JSON.parse(content);
}

function validateContent(data, responseSchema) {
    if (!responseSchema?.schema) return null;
    try {
        const Validator = require('jsonschema').Validator;
        const validation = new Validator().validate(data, responseSchema.schema);
        if (validation.valid) return null;
        return validation.errors
            .slice(0, 4)
            .map((error) => `${error.property || 'response'}:${error.message}`)
            .join('; ')
            .slice(0, 480);
    } catch (error) {
        return `validator_error:${error.message}`.slice(0, 480);
    }
}

async function requestUntraced(spec = {}) {
    const cfg = config({
        ...(spec.config || {}),
        ...(spec.timeoutMs !== undefined ? { timeoutMs: spec.timeoutMs } : {})
    });
    const requestData = {
        ...spec,
        requestId: requestId(spec.requestId),
        sessionId: sessionId(spec.sessionId),
        circuitKey: String(spec.circuitKey || 'default').slice(0, 64)
    };
    const startedAt = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? Date.now() : 0;
    const requestUrl = String(requestData.url || cfg.apiUrl || '').trim();
    const requestProvider = requestData.url ? providerForUrl(requestUrl) : cfg.provider;

    if (!cfg.enabled) return complete(requestData, cfg, 'disabled', startedAt);
    if (!requestUrl) return complete(requestData, cfg, 'provider_error', startedAt);
    if (requestProvider === 'openrouter' && !cfg.apiKey) {
        return complete(requestData, cfg, 'missing_api_key', startedAt);
    }
    if (requestData.circuitBreaker !== false && circuitIsOpen(cfg, requestData.circuitKey)) {
        return complete(requestData, cfg, 'circuit_open', startedAt);
    }

    const fetcher = transport || global.fetch;
    if (typeof fetcher !== 'function') return complete(requestData, cfg, 'provider_error', startedAt);

    const body = {
        model: cfg.model,
        messages: Array.isArray(requestData.messages) ? requestData.messages : []
    };
    if (supportsTemperature(cfg)) body.temperature = cfg.temperature;

    const maxCompletionTokens = completionLimit(cfg, requestData);
    if (maxCompletionTokens !== null) {
        body[cfg.completionLimitParam] = maxCompletionTokens;
    }

    if (requestProvider === 'openrouter') {
        if (cfg.reasoningEffort !== 'off') {
            body.reasoning = {
                effort: cfg.reasoningEffort,
                exclude: true
            };
        }
    } else {
        // `reasoning_effort` is the portable Chat Completions spelling used by
        // local servers such as LM Studio and Ollama. Map our disabled value
        // to the API's explicit `none`, so thinking models do not consume the
        // whole bounded completion budget before producing JSON.
        body.reasoning_effort = cfg.reasoningEffort === 'off'
            ? 'none'
            : cfg.reasoningEffort;
    }

    const effectiveResponseSchema = responseSchemaForConfig(requestData.responseSchema, cfg);
    if (effectiveResponseSchema) {
        body.response_format = {
            type: 'json_schema',
            json_schema: {
                name: effectiveResponseSchema.name,
                strict: true,
                schema: effectiveResponseSchema.schema
            }
        };
    }

    if (requestProvider === 'openrouter') {
        if (requestData.sessionId) body.session_id = requestData.sessionId;
        body.usage = { include: true };
    }

    if (requestProvider === 'openrouter') {
        const provider = providerOptions(cfg, requestData.provider);
        if (provider) body.provider = provider;
    }

    const promptEstimate = DialogueProtocol.requestSize(body.messages, effectiveResponseSchema);
    const promptLimits = [spec.maxPromptTokens, spec.maxTotalPromptTokens].filter(Number.isFinite);
    if (promptLimits.length && promptEstimate > Math.min(...promptLimits)) {
        return complete(requestData, cfg, 'prompt_budget', startedAt);
    }
    requestData.promptEstimate = promptEstimate;
    const controller = new AbortController();
    const timeout = cfg.timeoutMs > 0
        ? setTimeout(() => controller.abort(), Math.max(1, cfg.timeoutMs))
        : null;

    try {
        const headers = {
            'Content-Type': 'application/json'
        };
        if (cfg.apiKey) headers.Authorization = `Bearer ${cfg.apiKey}`;
        if (requestProvider === 'openrouter') {
            headers['HTTP-Referer'] = requestData.referer || 'http://localhost';
            headers['X-OpenRouter-Title'] = requestData.title || 'L2Node Bots';
        }
        const response = await fetcher(requestUrl, {
            method: 'POST',
            headers,
            body: JSON.stringify(body),
            signal: controller.signal
        });

        if (!response?.ok) {
            markFailure(cfg, requestData.circuitKey);
            return complete(requestData, cfg, 'provider_error', startedAt, {
                status: Number(response?.status || 0) || null,
                responsePreview: String(response?.statusText || '').slice(0, 240)
            });
        }

        const json = await response.json();
        const choice = json.choices?.[0] || {};
        const content = choice.message?.content;
        const finishReason = choice.finish_reason || null;
        const rawContent = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true)
            && typeof content === 'string' ? content.slice(0, 12000) : null;
        let data;
        if (finishReason === 'length') {
            return complete(requestData, cfg, 'output_truncated', startedAt, {
                usage: normalizeUsage(json.usage),
                finishReason,
                providerRequestId: json.id || null,
                rawContent,
                responsePreview: 'provider_output_truncated'
            });
        }
        try {
            data = parseContent(content);
        } catch (_) {
            markFailure(cfg, requestData.circuitKey);
            return complete(requestData, cfg, 'schema_error', startedAt, {
                usage: normalizeUsage(json.usage),
                finishReason,
                providerRequestId: json.id || null,
                rawContent,
                responsePreview: finishReason === 'length' ? 'provider_output_truncated' : null
            });
        }

        if (!data) {
            markFailure(cfg, requestData.circuitKey);
            return complete(requestData, cfg, 'schema_error', startedAt, {
                usage: normalizeUsage(json.usage),
                finishReason,
                providerRequestId: json.id || null,
                rawContent
            });
        }

        const validationError = validateContent(data, effectiveResponseSchema);
        if (validationError) {
            markFailure(cfg, requestData.circuitKey);
            return complete(requestData, cfg, 'schema_error', startedAt, {
                usage: normalizeUsage(json.usage),
                finishReason,
                providerRequestId: json.id || null,
                rawContent,
                responsePreview: validationError
            });
        }

        markSuccess(requestData.circuitKey);
        return complete(requestData, cfg, 'success', startedAt, {
            data,
            usage: normalizeUsage(json.usage),
            finishReason,
            providerRequestId: json.id || null,
            rawContent
        });
    } catch (err) {
        const outcome = err?.name === 'AbortError' ? 'timeout' : 'provider_error';
        markFailure(cfg, requestData.circuitKey);
        return complete(requestData, cfg, outcome, startedAt);
    } finally {
        if (timeout) clearTimeout(timeout);
    }
}

async function request(spec = {}) {
    const input = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? {
        messages: spec.messages || [],
        responseSchema: spec.responseSchema?.name || null,
        model: spec.config?.model || config().model,
        interactive: spec.interactive === true
    } : null;
    const metadata = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? {
        requestId: spec.requestId || null,
        sessionId: spec.sessionId || null,
        circuitKey: spec.circuitKey || null,
        source: spec.source || 'openrouter',
        model: spec.config?.model || config().model,
        botId: spec.botId || null,
        playerId: spec.playerId || null,
        turnId: spec.turnId || null
    } : null;
    return LangfuseTracing.withObservation(
        'openrouter.generation',
        input,
        metadata,
        async (observation) => {
            let result = await requestUntraced(spec);
            if (shouldRecoverTruncation(spec, result)) {
                const next = repairRequest(spec, result);
                if (next) result = repairedResult(result, await requestUntraced(next), 'truncation');
            } else if (shouldRepairSchema(spec, result)) {
                const next = repairRequest(spec, result);
                if (next) result = repairedResult(result, await requestUntraced(next));
            }
            if (observation && result?.telemetry) {
                const usage = result.usage || result.telemetry.usage || {};
                const effectiveConfig = config(result.telemetry.repairTriggered
                    ? repairConfig(spec)
                    : (spec.config || {}));
                const effectiveMaxTokens = completionLimit(effectiveConfig, {
                    ...spec,
                    interactive: spec.interactive === true
                });
                const modelParameters = {};
                if (supportsTemperature(effectiveConfig)) {
                    modelParameters.temperature = effectiveConfig.temperature;
                }
                if (effectiveMaxTokens !== null) {
                    modelParameters[effectiveConfig.completionLimitParam] = effectiveMaxTokens;
                }
                if (effectiveConfig.provider !== 'openai-compatible') {
                    modelParameters.reasoning = {
                        enabled: effectiveConfig.reasoningEffort !== 'off',
                        effort: effectiveConfig.reasoningEffort,
                        exclude: true
                    };
                }
                observation.update({
                    model: result.telemetry.model || null,
                    modelParameters,
                    usageDetails: {
                        input: Number(usage.promptTokens || 0),
                        // Langfuse usage buckets are additive. Reasoning tokens
                        // are a separate bucket, so visible output must exclude
                        // them; raw provider totals remain in metadata below.
                        output: Number(usage.visibleCompletionTokens || 0),
                        reasoning: Number(usage.reasoningTokens || 0),
                        total: Number(usage.totalTokens || 0)
                    },
                    costDetails: usage.cost != null && Number.isFinite(Number(usage.cost)) ? { total: Number(usage.cost) } : undefined,
                    metadata: {
                        outcome: result.telemetry.outcome,
                        status: result.telemetry.status,
                        finishReason: result.telemetry.finishReason,
                        interactive: spec.interactive === true,
                        repairType: result.telemetry.repairType || null,
                        completionTokens: Number(usage.completionTokens || 0),
                        reasoningTokens: Number(usage.reasoningTokens || 0),
                        visibleCompletionTokens: Number(usage.visibleCompletionTokens || 0),
                        cachedPromptTokens: Number(usage.cachedPromptTokens || 0),
                        cacheWriteTokens: Number(usage.cacheWriteTokens || 0),
                        maxCompletionTokens: effectiveMaxTokens
                    }
                });
                result.telemetry.traceId = observation.traceId || LangfuseTracing.activeTraceId();
                result.telemetry.observationId = observation.id || null;
            }
            return result;
        },
        'generation'
    );
}

const OpenRouterGateway = {
    OPENROUTER_URL,
    DEFAULTS,
    config,
    isConfigured,
    request,
    responseSchemaForConfig,

    setTransport(nextTransport) {
        transport = typeof nextTransport === 'function' ? nextTransport : null;
    },

    resetTransport() {
        transport = null;
    },

    resetCircuit() {
        circuits.clear();
    },

    metrics() {
        if (!(invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true)) return { enabled: false };
        return {
            ...metrics,
            averageLatencyMs: metrics.total > 0 ? metrics.totalLatencyMs / metrics.total : 0,
            circuits: Object.fromEntries([...circuits.entries()].map(([key, state]) => [key, { ...state }])),
            failureStreak: [...circuits.values()].reduce((sum, state) => sum + state.failureStreak, 0),
            circuitOpenedAt: [...circuits.values()].find((state) => state.openedAt)?.openedAt || 0
        };
    },

    resetMetrics() {
        Object.keys(metrics).forEach((key) => {
            if (key === 'last') metrics[key] = null;
            else metrics[key] = 0;
        });
    }
};

module.exports = OpenRouterGateway;
