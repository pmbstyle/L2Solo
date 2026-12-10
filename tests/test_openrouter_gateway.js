const assert = require('assert');

require('../src/Global');
invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics = true;

const OpenRouterGateway = invoke('GameServer/Bot/AI/OpenRouterGateway');
const DialogueRunner = invoke('GameServer/Bot/AI/BotDialogueRunner');
const Protocol = invoke('GameServer/Bot/AI/BotDialogueProtocol');

function response(body, status = 200) {
    return {
        ok: status >= 200 && status < 300,
        status,
        json: async () => body
    };
}

const baseConfig = {
    enabled: true,
    apiKey: 'test-key',
    apiUrl: OpenRouterGateway.OPENROUTER_URL,
    model: 'test/model',
    temperature: 0.35,
    reasoningEffort: 'low',
    completionLimitParam: 'max_completion_tokens',
    strictSchema: false,
    providerOrder: [],
    providerSort: '',
    allowFallbacks: true,
    requireParameters: true,
    timeoutMs: 1000,
    circuitBreakerFailureThreshold: 3,
    circuitBreakerOpenMs: 5000
};

const schema = {
    name: 'gateway_test',
    schema: {
        type: 'object',
        properties: { reply: { type: 'string' } },
        required: ['reply'],
        additionalProperties: false
    }
};

async function main() {
    try {
    OpenRouterGateway.resetMetrics();
    OpenRouterGateway.resetCircuit();

    let captured;
    OpenRouterGateway.setTransport(async (_url, init) => {
        captured = {
            headers: init.headers,
            body: JSON.parse(init.body)
        };
        return response({
            choices: [{ message: { content: JSON.stringify({ reply: 'hello' }) } }],
            usage: {
                prompt_tokens: 10,
                completion_tokens: 3,
                total_tokens: 13,
                completion_tokens_details: { reasoning_tokens: 2 },
                prompt_tokens_details: { cached_tokens: 4, cache_write_tokens: 5 },
                cost: 0.01
            }
        });
    });

    const success = await OpenRouterGateway.request({
        config: baseConfig,
        requestId: 'gateway-success',
        sessionId: 'hot-bot:1:player:2',
        messages: [{ role: 'user', content: 'hello' }],
        responseSchema: schema
    });

    assert.strictEqual(success.ok, true);
    assert.deepStrictEqual(success.data, { reply: 'hello' });
    assert.deepStrictEqual(success.usage, {
        promptTokens: 10,
        completionTokens: 3,
        reasoningTokens: 2,
        visibleCompletionTokens: 1,
        totalTokens: 13,
        cachedPromptTokens: 4,
        cacheWriteTokens: 5,
        cost: 0.01
    });
    assert.strictEqual(success.telemetry.requestId, 'gateway-success');
    assert.strictEqual(success.telemetry.sessionId, 'hot-bot:1:player:2');
    assert.strictEqual(captured.headers.Authorization, 'Bearer test-key');
    assert.strictEqual(captured.body.session_id, 'hot-bot:1:player:2');
    assert.deepStrictEqual(captured.body.usage, { include: true });
    assert.strictEqual(captured.body.max_completion_tokens, 320);
    assert.strictEqual(captured.body.temperature, 0.35);
    assert.deepStrictEqual(captured.body.reasoning, { effort: 'low', exclude: true });
    assert.strictEqual(captured.body.provider.require_parameters, true);
    assert.strictEqual(captured.body.response_format.type, 'json_schema');
    assert.strictEqual(captured.body.response_format.json_schema.strict, true);
    assert.deepStrictEqual(captured.body.response_format.json_schema.schema, schema.schema);

    let localUrl;
    let localHeaders;
    let localBody;
    OpenRouterGateway.setTransport(async (url, init) => {
        localUrl = url;
        localHeaders = init.headers;
        localBody = JSON.parse(init.body);
        return response({
            choices: [{ message: { content: JSON.stringify({ reply: 'local hello' }) } }],
            usage: { prompt_tokens: 4, completion_tokens: 2, total_tokens: 6 }
        });
    });
    const local = await OpenRouterGateway.request({
        config: {
            ...baseConfig,
            apiKey: '',
            apiUrl: 'http://127.0.0.1:1234/v1/chat/completions',
            model: 'local-model',
            completionLimitParam: 'max_tokens',
            reasoningEffort: 'off'
        },
        requestId: 'gateway-local',
        sessionId: 'local-session',
        messages: [{ role: 'user', content: 'hello local' }],
        responseSchema: schema
    });
    assert.strictEqual(local.ok, true);
    assert.deepStrictEqual(local.data, { reply: 'local hello' });
    assert.strictEqual(localUrl, 'http://127.0.0.1:1234/v1/chat/completions');
    assert.strictEqual(localHeaders.Authorization, undefined, 'local providers may omit Authorization');
    assert.strictEqual(localHeaders['HTTP-Referer'], undefined);
    assert.strictEqual(localHeaders['X-OpenRouter-Title'], undefined);
    assert.strictEqual(localBody.max_tokens, 320);
    assert.strictEqual(localBody.max_completion_tokens, undefined);
    assert.strictEqual(localBody.temperature, 0.35);
    assert.strictEqual(localBody.reasoning, undefined);
    assert.strictEqual(localBody.reasoning_effort, 'none');
    assert.strictEqual(localBody.session_id, undefined);
    assert.strictEqual(localBody.usage, undefined);
    assert.strictEqual(localBody.provider, undefined);
    assert.strictEqual(localBody.response_format.type, 'json_schema');

    const configuredSchema = {
        name: 'configured_gateway_test',
        schema: {
            type: 'object',
            properties: {
                action: { type: 'string', enum: ['say', 'offer_resources'] },
                reply: { type: 'string' },
                tradeItemId: { type: 'number', minimum: 0 },
                context: {
                    type: 'object',
                    properties: {
                        label: { type: 'string' },
                        itemId: { type: 'number', minimum: 0 }
                    },
                    required: ['label'],
                    additionalProperties: false
                }
            },
            required: ['action', 'reply'],
            additionalProperties: false
        }
    };
    let configuredBody;
    OpenRouterGateway.setTransport(async (_url, init) => {
        configuredBody = JSON.parse(init.body);
        return response({
            choices: [{
                message: {
                    content: JSON.stringify({
                        action: 'say',
                        reply: 'Hello.',
                        tradeItemId: null,
                        context: null
                    })
                }
            }]
        });
    });
    const configured = await OpenRouterGateway.request({
        config: {
            ...baseConfig,
            model: 'test/reasoning-model',
            temperature: null,
            completionLimitParam: 'max_tokens',
            strictSchema: true,
            providerOrder: ['OpenAI'],
            providerSort: 'price',
            allowFallbacks: false,
            reasoningEffort: 'low'
        },
        requestId: 'configured-model-success',
        interactive: true,
        messages: [{ role: 'user', content: 'Hello' }],
        responseSchema: configuredSchema
    });
    assert.strictEqual(configured.ok, true);
    assert.strictEqual(configuredBody.max_tokens, undefined, 'interactive requests do not carry a completion limit');
    assert.strictEqual(configuredBody.temperature, undefined, 'an empty configured temperature must be omitted');
    assert.deepStrictEqual(configuredBody.reasoning, { effort: 'low', exclude: true });
    assert.deepStrictEqual(configuredBody.provider, {
        order: ['OpenAI'],
        sort: 'price',
        allow_fallbacks: false,
        require_parameters: true
    });
    const effectiveSchema = configuredBody.response_format.json_schema.schema;
    assert.deepStrictEqual(effectiveSchema.required, ['action', 'reply', 'tradeItemId', 'context']);
    assert.deepStrictEqual(effectiveSchema.properties.action.type, 'string');
    assert.deepStrictEqual(effectiveSchema.properties.tradeItemId.type, ['number', 'null']);
    assert.deepStrictEqual(effectiveSchema.properties.context.type, ['object', 'null']);
    assert.deepStrictEqual(effectiveSchema.properties.context.required, ['label', 'itemId']);
    assert.deepStrictEqual(effectiveSchema.properties.context.properties.itemId.type, ['number', 'null']);
    assert.deepStrictEqual(configuredSchema.schema.required, ['action', 'reply'], 'schema adaptation must not mutate caller schemas');
    assert.deepStrictEqual(configuredSchema.schema.properties.tradeItemId.type, 'number');

    OpenRouterGateway.resetCircuit();
    const repairBodies = [];
    OpenRouterGateway.setTransport(async (_url, init) => {
        repairBodies.push(JSON.parse(init.body));
        if (repairBodies.length === 1) {
            return response({
                choices: [{ message: { content: '{"reply":' } }],
                usage: { prompt_tokens: 7, completion_tokens: 2, total_tokens: 9 }
            });
        }
        return response({
            choices: [{ message: { content: JSON.stringify({ reply: 'repaired' }) } }],
            usage: { prompt_tokens: 11, completion_tokens: 4, total_tokens: 15 }
        });
    });
    const repaired = await OpenRouterGateway.request({
        config: { ...baseConfig, maxTokens: 320 },
        requestId: 'gateway-repair',
        messages: [{ role: 'system', content: 'Reply in French.' }, { role: 'user', content: 'repair me' }],
        responseSchema: schema,
        repairSchema: true
    });
    assert.strictEqual(repaired.ok, true);
    assert.deepStrictEqual(repaired.data, { reply: 'repaired' });
    assert.strictEqual(repairBodies[0].max_completion_tokens, 320);
    assert.strictEqual(repairBodies[1].max_completion_tokens, 2048);
    assert.deepStrictEqual(repairBodies[1].messages.map(message => message.role), ['system', 'user']);
    assert.match(repairBodies[1].messages[0].content, /^Reply in French\./);
    assert.deepStrictEqual(repairBodies[1].messages[1], repairBodies[0].messages[1]);
    assert.strictEqual(repaired.telemetry.attempts, 2);
    assert.strictEqual(repaired.telemetry.repairTriggered, true);
    assert.strictEqual(repaired.telemetry.initialRawContent, '{"reply":');
    assert.strictEqual(repaired.usage.totalTokens, 24, 'repair usage must include both provider attempts');
    assert.strictEqual(repaired.usage.cost, null, 'unknown cost cannot become zero after a repair');

    const cappedBodies = [];
    OpenRouterGateway.setTransport(async (_url, init) => {
        cappedBodies.push(JSON.parse(init.body));
        return response({ choices: [{ message: { content: cappedBodies.length === 1 ? '{' : '{"reply":"ok"}' } }],
            usage: { prompt_tokens: 100, completion_tokens: cappedBodies.length === 1 ? 900 : 50, cost: null } });
    });
    const capped = await OpenRouterGateway.request({ config: baseConfig, requestId: 'capped-repair',
        messages: [], responseSchema: schema, repairSchema: true, maxCompletionTokens: 1000, maxTotalCompletionTokens: 1200 });
    assert.strictEqual(capped.ok, true);
    assert.strictEqual(cappedBodies[1].max_completion_tokens, 300, 'repair must fit the remaining whole-turn output budget');
    assert.strictEqual(capped.usage.completionTokens, 950);
    assert.strictEqual(capped.usage.cost, null);
    let exhaustedCalls = 0;
    OpenRouterGateway.setTransport(async () => {
        exhaustedCalls++;
        return response({ choices: [{ message: { content: '{' } }], usage: { completion_tokens: 1100 } });
    });
    const exhausted = await OpenRouterGateway.request({ config: baseConfig, requestId: 'exhausted-repair',
        messages: [], responseSchema: schema, repairSchema: true, maxCompletionTokens: 1200, maxTotalCompletionTokens: 1200 });
    assert.strictEqual(exhausted.ok, false);
    assert.strictEqual(exhaustedCalls, 1, 'an exhausted turn cannot start a rescue request');

    for (const reportUsage of [true, false]) {
        let promptCalls = 0, promptSpent = 0;
        const turnSchema = { name: 'bounded_dialogue', schema: {
            type: 'object', properties: { action: { type: 'string' }, reply: { type: 'string' }, topic: { type: 'string' } },
            required: ['action', 'reply', 'topic'], additionalProperties: false
        } };
        OpenRouterGateway.setTransport(async (_url, init) => {
            const body = JSON.parse(init.body);
            const prompt = Protocol.requestSize(body.messages, body.response_format.json_schema);
            promptCalls++; promptSpent += prompt;
            const round = Math.floor((promptCalls - 1) / 2);
            const data = { action: round < 2 ? 'inspect_self' : 'say', topic: round ? 'skills' : 'inventory', reply: round < 2 ? '' : 'Done.' };
            return response({ choices: [{ message: { content: promptCalls % 2 ? '{' : JSON.stringify(data) } }],
                ...(reportUsage ? { usage: { prompt_tokens: prompt, completion_tokens: 10, total_tokens: prompt + 10 } } : {}) });
        });
        const boundedTurn = await DialogueRunner.run({
            messages: Protocol.messages('context '.repeat(1200), { bot: { name: 'BudgetBot' }, playerMessage: 'Read my state.' }),
            isRead: action => action === 'inspect_self', read: async () => ({ ok: true, rows: [] }),
            generate: async round => {
                const boundedMessages = Protocol.fitMessages(round.messages, turnSchema, round.maxPromptTokens);
                if (!boundedMessages) return { ok: false, reason: 'dialogue_prompt_budget' };
                const value = await OpenRouterGateway.request({ config: baseConfig, circuitBreaker: false, repairSchema: true,
                    responseSchema: turnSchema, messages: boundedMessages,
                    maxCompletionTokens: round.maxCompletionTokens, maxTotalCompletionTokens: round.maxTotalCompletionTokens,
                    maxPromptTokens: round.maxPromptTokens, maxTotalPromptTokens: round.maxTotalPromptTokens });
                return value.ok ? { ...value.data, usage: value.usage, accountedPromptTokens: value.accountedPromptTokens } : value;
            }
        });
        assert(promptSpent <= Protocol.MAX_TURN_PROMPT_TOKENS, `schema repair exceeded whole-turn prompt budget: ${promptSpent}`);
        if (reportUsage) assert.strictEqual(boundedTurn.usage.promptTokens, promptSpent, 'all dispatched repair attempts remain accounted');
        else assert.strictEqual(boundedTurn.usage, null, 'estimated admission charges cannot masquerade as provider usage');
        assert(promptCalls < 6, 'the last repair must be refused before dispatch when its prompt will not fit');

    }

    OpenRouterGateway.resetCircuit();
    let configuredSummaryBody;
    OpenRouterGateway.setTransport(async (_url, init) => {
        configuredSummaryBody = JSON.parse(init.body);
        return response({ choices: [{ message: { content: JSON.stringify({ reply: 'summary' }) } }] });
    });
    await OpenRouterGateway.request({
        config: { ...baseConfig, completionLimitParam: 'max_tokens', maxTokens: 220 },
        requestId: 'configured-summary-limit',
        messages: [{ role: 'user', content: 'summary' }]
    });
    assert.strictEqual(configuredSummaryBody.max_tokens, 220, 'the configured completion limit field must be used');
    assert.strictEqual(configuredSummaryBody.max_completion_tokens, undefined);

    OpenRouterGateway.resetCircuit();
    OpenRouterGateway.setTransport(async () => response({ error: { message: 'unavailable' } }, 503));
    for (let index = 0; index < 3; index += 1) {
        const failed = await OpenRouterGateway.request({ config: baseConfig, requestId: `failure-${index}` });
        assert.strictEqual(failed.ok, false);
        assert.strictEqual(failed.reason, 'provider_error');
    }
    const circuitOpen = await OpenRouterGateway.request({ config: baseConfig, requestId: 'failure-circuit' });
    assert.strictEqual(circuitOpen.reason, 'circuit_open');

    OpenRouterGateway.resetCircuit();
    OpenRouterGateway.setTransport(async () => response({ error: { message: 'hot unavailable' } }, 503));
    for (let index = 0; index < 3; index += 1) {
        await OpenRouterGateway.request({
            config: { ...baseConfig, circuitBreakerFailureThreshold: 3 },
            circuitKey: 'hot',
            requestId: `hot-failure-${index}`,
            messages: []
        });
    }
    OpenRouterGateway.setTransport(async () => response({
        choices: [{ message: { content: JSON.stringify({ reply: 'cold is still available' }) } }]
    }));
    const coldScope = await OpenRouterGateway.request({
        config: baseConfig,
        circuitKey: 'cold',
        requestId: 'cold-scope',
        messages: []
    });
    assert.strictEqual(coldScope.ok, true, 'hot failures must not change cold chat circuit behavior');

    OpenRouterGateway.resetCircuit();
    OpenRouterGateway.setTransport(async () => response({
        choices: [{ message: { content: JSON.stringify({ reply: 'no usage' }) } }]
    }));
    const noUsage = await OpenRouterGateway.request({ config: baseConfig, requestId: 'missing-usage' });
    assert.strictEqual(noUsage.ok, true);
    assert.strictEqual(noUsage.usage, null, 'missing provider usage must remain an explicit null');
    assert.strictEqual(noUsage.telemetry.usage, null);

    OpenRouterGateway.resetCircuit();
    OpenRouterGateway.setTransport((_url, init) => new Promise((_resolve, reject) => {
        init.signal.addEventListener('abort', () => {
            const error = new Error('aborted by timeout');
            error.name = 'AbortError';
            reject(error);
        }, { once: true });
    }));
    const timedOut = await OpenRouterGateway.request({
        config: { ...baseConfig, timeoutMs: 5, circuitBreakerFailureThreshold: 10 },
        requestId: 'timeout'
    });
    assert.strictEqual(timedOut.reason, 'timeout');

    OpenRouterGateway.resetCircuit();
    let interactiveSignalAborted = false;
    OpenRouterGateway.setTransport(async (_url, init) => {
        init.signal.addEventListener('abort', () => { interactiveSignalAborted = true; }, { once: true });
        await new Promise((resolve) => setTimeout(resolve, 20));
        return response({ choices: [{ message: { content: JSON.stringify({ reply: 'no artificial timeout' }) } }] });
    });
    const interactive = await OpenRouterGateway.request({
        config: { ...baseConfig, timeoutMs: 0 },
        circuitKey: 'interactive-bot:1:player:2',
        circuitBreaker: false,
        requestId: 'interactive-no-timeout'
    });
    assert.strictEqual(interactive.ok, true, 'interactive chat must wait for the provider instead of timing out locally');
    assert.strictEqual(interactiveSignalAborted, false, 'interactive chat must not abort the provider request');

    OpenRouterGateway.resetCircuit();
    OpenRouterGateway.setTransport(async () => response({ error: { message: 'background failure' } }, 503));
    for (let index = 0; index < 3; index += 1) {
        await OpenRouterGateway.request({ config: baseConfig, circuitKey: 'background', requestId: `background-failure-${index}` });
    }
    OpenRouterGateway.setTransport(async () => response({ choices: [{ message: { content: JSON.stringify({ reply: 'interactive recovered' }) } }] }));
    const circuitBypass = await OpenRouterGateway.request({
        config: baseConfig,
        circuitKey: 'background',
        circuitBreaker: false,
        requestId: 'interactive-circuit-bypass'
    });
    assert.strictEqual(circuitBypass.ok, true, 'interactive chat must not inherit a background circuit breaker');

    OpenRouterGateway.resetCircuit();
    OpenRouterGateway.setTransport(async () => response({
        choices: [{ message: { content: '{not-json' } }]
    }));
    const invalid = await OpenRouterGateway.request({ config: baseConfig, requestId: 'schema-error' });
    assert.strictEqual(invalid.reason, 'schema_error');

    OpenRouterGateway.resetCircuit();
    let truncationAttempts = 0;
    const truncationBodies = [];
    OpenRouterGateway.setTransport(async (_url, init) => {
        truncationBodies.push(JSON.parse(init.body));
        truncationAttempts += 1;
        if (truncationAttempts === 1) {
            return response({
                choices: [{
                    finish_reason: 'length',
                    message: { content: '{"action":' }
                }],
                usage: {
                    prompt_tokens: 20,
                    completion_tokens: 640,
                    total_tokens: 660,
                    completion_tokens_details: { reasoning_tokens: 600 }
                }
            });
        }
        return response({
            choices: [{
                finish_reason: 'stop',
                message: { content: JSON.stringify({ reply: 'recovered' }) }
            }],
            usage: { prompt_tokens: 22, completion_tokens: 8, total_tokens: 30 }
        });
    });
    const truncated = await OpenRouterGateway.request({
        config: { ...baseConfig, circuitBreakerFailureThreshold: 1 },
        circuitKey: 'truncated',
        circuitBreaker: false,
        interactive: true,
        requestId: 'output-truncated',
        messages: [{ role: 'user', content: 'recover a truncated decision' }],
        responseSchema: schema,
        repairSchema: true
    });
    assert.strictEqual(truncated.ok, true);
    assert.strictEqual(truncated.telemetry.repairType, 'truncation');
    assert.strictEqual(truncated.telemetry.initialOutcome, 'output_truncated');
    assert.strictEqual(truncationBodies[0].max_completion_tokens, undefined);
    assert.strictEqual(truncationBodies[1].max_completion_tokens, undefined);
    assert.strictEqual(truncated.usage.reasoningTokens, 600);
    assert.strictEqual(truncated.usage.visibleCompletionTokens, 48);

    OpenRouterGateway.setTransport(async () => response({
        choices: [{ message: { content: JSON.stringify({ reply: 'circuit remains healthy' }) } }]
    }));
    const afterTruncation = await OpenRouterGateway.request({
        config: { ...baseConfig, circuitBreakerFailureThreshold: 1 },
        circuitKey: 'truncated',
        requestId: 'after-output-truncated',
        messages: []
    });
    assert.strictEqual(afterTruncation.ok, true, 'truncation must not open the provider circuit');

    OpenRouterGateway.setTransport(async () => {
        throw new Error('transport should not be called');
    });
    const disabled = await OpenRouterGateway.request({
        config: { ...baseConfig, enabled: false },
        requestId: 'disabled'
    });
    assert.strictEqual(disabled.reason, 'disabled');
    const missingKey = await OpenRouterGateway.request({
        config: { ...baseConfig, apiKey: '' },
        requestId: 'missing-key'
    });
    assert.strictEqual(missingKey.reason, 'missing_api_key');

    const metrics = OpenRouterGateway.metrics();
    assert.ok(metrics.success >= 1);
    assert.ok(metrics.timeout >= 1);
    assert.ok(metrics.providerError >= 3);
    assert.ok(metrics.schemaError >= 1);
    assert.ok(metrics.outputTruncated >= 1);
    assert.ok(metrics.circuitOpen >= 1);

    console.log('OpenRouter gateway checks passed');
    } finally {
        OpenRouterGateway.resetTransport();
        OpenRouterGateway.resetCircuit();
    }
}

main().catch((error) => {
    console.error(error);
    process.exit(1);
});
