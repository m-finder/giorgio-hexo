const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { test } = require('node:test');
const vm = require('node:vm');

const script = fs.readFileSync(path.join(__dirname, '../src/browser.js'), 'utf8');

function preview(baseTarget) {
  const handlers = new Map();
  const visits = [];
  const location = {
    href: 'http://127.0.0.1:43210/posts/one/',
    origin: 'http://127.0.0.1:43210',
    assign: url => visits.push(url),
  };
  const document = {
    querySelector: () => baseTarget ? { target: baseTarget } : null,
    addEventListener: (name, handler) => handlers.set(name, handler),
  };
  const window = {};
  vm.runInNewContext(script, { window, document, location, URL });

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
  return { window, visits, click };
}

test('theme links requesting another tab navigate inside the preview', () => {
  const app = preview();
  assert.equal(app.click('http://127.0.0.1:43210/about/', { target: '_blank' }).prevented, true);
  assert.deepEqual(app.visits, ['http://127.0.0.1:43210/about/']);
});

test('external and non-web popup links cannot leave the preview', () => {
  const app = preview();
  for (const href of ['https://example.com/', 'mailto:a@example.com', 'file:///C:/test']) {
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
