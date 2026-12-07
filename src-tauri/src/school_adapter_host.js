// 注入教务页的受限宿主：为本地适配脚本提供交互与候选接收桥接，并关联运行标识。
// 在函数作用域内执行脚本，不提供应用 IPC 或直接写库能力，候选仍须本人预览确认。
// Independently implemented bridge host; no upstream wrapper code is used.
// Only the pinned, locally bundled adapter source is supplied by native code.
(function (source, runId) {
  'use strict';
  if (window.__campusSchoolAdapter) window.__campusSchoolAdapter.cancel();
  const limit = 512 * 1024;
  let alive = true, done = false, error, queued, pending, sequence = 0;
  let candidate = { courses: [], timeSlots: [], config: {} };
  const size = value => new TextEncoder().encode(JSON.stringify(value)).length;
  const fail = code => { error = code; done = true; candidate = null; if (pending) { const p = pending; pending = null; p.reject(new Error(code)); } };
  const text = value => String(value == null ? '' : value).slice(0, 8192);
  function parse(value) {
    if (typeof value !== 'string' || value.length > limit) throw new Error('SCHOOL_ADAPTER_INVALID_DATA');
    const parsed = JSON.parse(value);
    if (size(parsed) > limit) throw new Error('SCHOOL_CAPTURE_TOO_LARGE');
    return parsed;
  }
  function pick(value, keys) {
    if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('SCHOOL_ADAPTER_INVALID_DATA');
    const out = {};
    for (const key of keys) if (Object.prototype.hasOwnProperty.call(value, key)) {
      const item = value[key];
      if (typeof item === 'string') out[key] = item.slice(0, 8192);
      else if (typeof item === 'number' && Number.isFinite(item) || typeof item === 'boolean' || item === null) out[key] = item;
      else if (key === 'weeks' && Array.isArray(item) && item.length <= 100) out[key] = item.filter(n => Number.isInteger(n) && n > 0 && n <= 100);
    }
    return out;
  }
  const courseKeys = ['name','teacher','position','day','startSection','endSection','weeks','color','customStartTime','customEndTime','isCustomTime','remark','credit'];
  const configKeys = ['semesterStartDate','semesterTotalWeeks','firstDayOfWeek','showWeekend','maxSection'];
  function courses(value) {
    if (!Array.isArray(value) || value.length > 5000) throw new Error('SCHOOL_ADAPTER_INVALID_DATA');
    return value.map(item => pick(item, courseKeys));
  }
  function slots(value) {
    if (!Array.isArray(value) || value.length > 100) throw new Error('SCHOOL_ADAPTER_INVALID_DATA');
    return value.map(item => pick(item, ['number','startTime','endTime']));
  }
  async function save(key, raw) {
    if (!alive || done) throw new Error('SCHOOL_CAPTURE_CANCELLED');
    const value = parse(raw);
    if (key === 'courses') candidate.courses = courses(value);
    if (key === 'timeSlots') candidate.timeSlots = slots(value);
    if (key === 'config') candidate.config = pick(value, configKeys);
    if (key === 'comboSchedule') {
      candidate.comboSchedule = pick(value, ['name','semesterStartDate','semesterTotalWeeks']);
      if (value.courses !== undefined) candidate.comboSchedule.courses = courses(value.courses);
      if (value.timeSlots !== undefined) candidate.comboSchedule.timeSlots = slots(value.timeSlots);
      if (value.config !== undefined) candidate.comboSchedule.config = pick(value.config, configKeys);
    }
    if (size(candidate) > limit) { fail('SCHOOL_CAPTURE_TOO_LARGE'); throw new Error(error); }
    return true;
  }
  function ask(kind, title, content, defaultText, validator, items, defaultSelectedIndex) {
    if (!alive || done) return Promise.reject(new Error('SCHOOL_CAPTURE_CANCELLED'));
    if (pending) return Promise.reject(new Error('SCHOOL_ADAPTER_INTERACTION_BUSY'));
    const interaction = { requestId: runId + ':' + (++sequence), kind, title: text(title) };
    if (content != null) interaction.content = text(content);
    if (defaultText != null) interaction.defaultText = text(defaultText);
    if (items) { interaction.items = items; interaction.defaultSelectedIndex = defaultSelectedIndex; }
    queued = interaction;
    return new Promise((resolve, reject) => { pending = { interaction, resolve, reject, validator }; });
  }
  const promiseBridge = Object.freeze({
    showAlert: (title, content, confirmText) => ask('alert', title, content),
    showPrompt: (title, tip, defaultText, validatorJsFunction) => ask('prompt', title, tip, defaultText, validatorJsFunction),
    showSingleSelection: (title, itemsJsonString, defaultSelectedIndex = 0) => {
      try {
        const items = parse(itemsJsonString);
        if (!Array.isArray(items) || items.length > 500 || items.some(item => typeof item !== 'string')) throw new Error('SCHOOL_ADAPTER_INVALID_ITEMS');
        return ask('selection', title, undefined, undefined, undefined, items.map(text), defaultSelectedIndex);
      } catch (cause) { return Promise.reject(cause); }
    },
    saveImportedCourses: raw => save('courses', raw),
    savePresetTimeSlots: raw => save('timeSlots', raw),
    saveCourseConfig: raw => save('config', raw),
    saveComboSchedule: raw => save('comboSchedule', raw)
  });
  const bridge = Object.freeze({ showToast: () => {}, notifyTaskCompletion: () => { if (alive && !done) done = true; } });
  const controller = Object.freeze({
    poll() {
      const result = { runId, done, error };
      if (queued) { result.interaction = queued; queued = undefined; }
      if (done && !error && alive) result.payload = candidate;
      return result;
    },
    resolve(requestId, value) {
      if (!alive || done || !pending || pending.interaction.requestId !== requestId) return false;
      if (value === null) { fail('SCHOOL_CAPTURE_CANCELLED'); return true; }
      const p = pending;
      if (p.interaction.kind === 'alert' && value === false) { fail('SCHOOL_CAPTURE_CANCELLED'); return true; }
      if (p.interaction.kind === 'alert' && typeof value !== 'boolean') return false;
      if (p.interaction.kind === 'selection' && (!Number.isInteger(value) || value < 0 || value >= p.interaction.items.length)) return false;
      if (p.interaction.kind === 'prompt') {
        if (typeof value !== 'string' || value.length > 8192) return false;
        if (p.validator) {
          try {
            const validator = typeof p.validator === 'function' ? p.validator : validators[p.validator];
            if (typeof validator !== 'function') throw new Error('SCHOOL_ADAPTER_INVALID_VALIDATOR');
            const result = validator(value);
            if (typeof result === 'string') { queued = { ...p.interaction, content: text(result), defaultText: value }; return true; }
            if (result !== false) throw new Error('SCHOOL_ADAPTER_INVALID_VALIDATOR');
          } catch (_) { fail('SCHOOL_ADAPTER_INVALID_VALIDATOR'); return false; }
        }
      }
      pending = null; p.resolve(value); return true;
    },
    cancel() { if (!alive) return; fail('SCHOOL_CAPTURE_CANCELLED'); alive = false; }
  });
  window.__campusSchoolAdapter = controller;
  window.shiguangBridgePromise = window.AndroidBridgePromise = promiseBridge;
  window.shiguangBridge = window.AndroidBridge = bridge;
  // Capture named validators in the adapter's lexical scope, not page globals.
  const validators = Object.create(null);
  const names = Array.from(source.matchAll(/(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(/g), m => m[1]);
  const expose = names.map(name => `validators[${JSON.stringify(name)}] = typeof ${name} === 'function' ? ${name} : undefined;`).join('\n');
  try {
    new Function('window', 'shiguangBridgePromise', 'AndroidBridgePromise', 'shiguangBridge', 'AndroidBridge', 'validators',
      source + '\n' + expose)(window, promiseBridge, promiseBridge, bridge, bridge, validators);
  } catch (_) { fail('SCHOOL_ADAPTER_FAILED'); }
  return controller;
})
