const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const vm = require('node:vm');

const script = fs.readFileSync(path.join(__dirname, '../src/browser.js'), 'utf8');

function preview(baseTarget, platform = 'Win32') {
  const handlers = new Map();
  const visits = [];
  const messages = [];
  const location = {
    href: 'http://127.0.0.1:43210/posts/one/',
    origin: 'http://127.0.0.1:43210',
    assign: url => visits.push(url),
  };
  const document = {
    querySelector: () => baseTarget ? { target: baseTarget } : null,
    addEventListener: (name, handler) => handlers.set(name, handler),
  };
  const window = { ipc: { postMessage: message => messages.push(message) } };
  vm.runInNewContext(script, { window, document, location, URL, navigator: { platform } });

  function click(href, options = {}) {
    const { target, ...eventOptions } = options;
    const link = { href, target: target || '', hasAttribute: () => false };
    const event = {
      type: 'click',
      target: { closest: () => link },
      prevented: false,
      preventDefault() { this.prevented = true; },
      ...eventOptions,
    };
    handlers.get(event.type)(event);
    return event;
  }
  function key(key, options = {}) {
    const event = { key, prevented: false, preventDefault() { this.prevented = true; }, ...options };
    handlers.get('keydown')(event);
    return event;
  }
  return { window, visits, click, key, messages };
}

test('theme links requesting another tab navigate inside the preview', () => {
  const app = preview();
  assert.equal(app.click('http://127.0.0.1:43210/about/', { target: '_blank' }).prevented, true);
  assert.deepEqual(app.visits, ['http://127.0.0.1:43210/about/']);
});

test('external popup links are forwarded to native navigation', () => {
  const app = preview();
  for (const href of ['https://example.com/', 'http://example.com/']) {
    assert.equal(app.click(href, { target: '_blank' }).prevented, true);
    assert.equal(app.window.open(href), null);
    assert.deepEqual(app.visits.splice(0), [href, href]);
  }
});

test('external modifier and middle clicks are forwarded to native navigation', () => {
  const app = preview();
  for (const options of [{ ctrlKey: true }, { metaKey: true }, { shiftKey: true },
    { type: 'auxclick', button: 1 }]) {
    assert.equal(app.click('https://example.com/', options).prevented, true);
  }
  assert.deepEqual(app.visits, Array(4).fill('https://example.com/'));
});

test('non-web popup links cannot leave the preview', () => {
  const app = preview();
  for (const href of ['mailto:a@example.com', 'file:///C:/test', 'javascript:alert(1)']) {
    assert.equal(app.click(href, { target: '_blank' }).prevented, true);
    assert.equal(app.window.open(href), null);
  }
  assert.deepEqual(app.visits, []);
});

test('window.open follows relative preview routes in the same view', () => {
  const app = preview();
  assert.equal(app.window.open('../../about/'), null);
  assert.deepEqual(app.visits, ['http://127.0.0.1:43210/about/']);
});

test('modifier and middle clicks stay inside the preview', () => {
  const app = preview();
  for (const options of [{ ctrlKey: true }, { metaKey: true }, { shiftKey: true },
    { type: 'auxclick', button: 1 }]) {
    assert.equal(app.click('http://127.0.0.1:43210/about/', options).prevented, true);
  }
  assert.equal(app.visits.length, 4);
});

test('a theme-wide base target cannot open another window', () => {
  const app = preview('_blank');
  assert.equal(app.click('http://127.0.0.1:43210/about/').prevented, true);
  assert.deepEqual(app.visits, ['http://127.0.0.1:43210/about/']);
});

test('ordinary preview navigation keeps the webview default handling', () => {
  const app = preview();
  assert.equal(app.click('http://127.0.0.1:43210/about/').prevented, false);
  assert.deepEqual(app.visits, []);
});

test('preview shortcuts return to editing and refresh while the webview has focus', () => {
  for (const [platform, modifier] of [['Win32', 'ctrlKey'], ['Linux x86_64', 'ctrlKey'], ['MacIntel', 'metaKey']]) {
    const app = preview(undefined, platform);
    app.messages.length = 0;
    for (const [key, options] of [['Escape', {}], ['Enter', { [modifier]: true }],
      ['r', { [modifier]: true }], ['F5', {}], ['w', { [modifier]: true }]]) {
      assert.equal(app.key(key, options).prevented, true, platform);
    }
    assert.deepEqual(app.messages, ['back', 'back', 'refresh', 'refresh', 'quit']);
    assert.equal(app.key('s', { [modifier]: true }).prevented, true);
  }
});

test('preview shortcuts preserve typing and IME composition', () => {
  const app = preview();
  app.messages.length = 0;
  for (const [key, options] of [['Enter', {}], ['r', {}], ['Escape', { isComposing: true }],
    ['r', { ctrlKey: true, altKey: true }], ['Enter', { ctrlKey: true, shiftKey: true }]]) {
    assert.equal(app.key(key, options).prevented, false);
  }
  assert.deepEqual(app.messages, []);
});
