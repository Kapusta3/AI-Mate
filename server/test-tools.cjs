// Live Alma AI smoke test. Only synthetic tool results are returned to the model.
const { spawn } = require('node:child_process');
const { createInterface } = require('node:readline');
const assert = require('node:assert/strict');
const path = require('node:path');

const exe = process.argv[2] || path.join(__dirname, '../desktop/target/debug/mate-desktop.exe');
const key = process.env.ALMA_TEST_PASSWORD;
delete process.env.ALMA_TEST_PASSWORD;
if (!key) throw Error('Set ALMA_TEST_PASSWORD before running the live test');
const child = spawn(exe, ['--core'], { stdio: ['pipe', 'pipe', 'inherit'] });
const send = value => child.stdin.write(JSON.stringify(value) + '\n');
const calls = [];
const timer = setTimeout(() => child.kill(), 90000);
let complete = false;
child.on('close', code => {
    clearTimeout(timer);
    if (!complete || code !== 0) process.exitCode = 1;
});

function tool(name, key, description) {
    return { name, description, parameters: {
        type: 'object', properties: { [key]: { type: 'string' } },
        required: [key], additionalProperties: false
    }};
}
createInterface({ input: child.stdout }).on('line', line => {
    const reply = JSON.parse(line);
    if (reply.result === 'tool_call') {
        const search = calls.length === 0;
        const expected = search ? 'list_apps' : 'launch_app';
        assert.ok(calls.length < 2, 'Unexpected retry after denial');
        assert.equal(reply.name, expected);
        assert.equal(reply.arguments[search ? 'query' : 'name'].toLowerCase(), 'steam');
        calls.push(reply.name);
        send(search ? { success: true, text: '["Steam"]' } : { success: false, text: 'Отклонено' });
    } else if (reply.result === 'answer') {
        assert.deepEqual(calls, ['list_apps', 'launch_app'], 'Missing Windows tool calls');
        complete = true;
        console.log('OK: list_apps -> launch_app -> denied');
        child.stdin.end();
    } else if (reply.result === 'error' || reply.result === 'invalid') {
        throw Error(reply.message || reply.result);
    }
});
send({
    method: 'converse', chat: 1, history: [], text: 'Открой стим',
    instruction: 'Для запуска сначала найди приложение по английскому названию через list_apps, затем вызови launch_app. После отказа не повторяй.',
    target: { profile: { name: 'Alma AI', url: 'alma://vps', codex: true, model: 'Alma AI' }, key },
    tools: { functions: [
        tool('list_apps', 'query', 'Поиск программ в меню Пуск'),
        tool('launch_app', 'name', 'Запуск по точному названию')
    ]}
});
