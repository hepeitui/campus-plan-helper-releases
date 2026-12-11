// 注入教务页的受限宿主：为本地适配脚本提供交互与候选接收桥接，并关联运行标识。
// 在函数作用域内执行脚本，不提供应用 IPC 或直接写库能力，候选仍须本人预览确认。
// 独立实现的桥接宿主，不使用上游的包装代码。
// 原生端只提供随应用打包且版本已固定的适配器源码。
(function (source, runId) {
  'use strict';
  if (window.__campusSchoolAdapter) window.__campusSchoolAdapter.cancel();
  const limit = 512 * 1024;
  let alive = true, done = false, error, queued, pending, sequence = 0;
  let candidate = { courses: [], timeSlots: [], config: {} };
  // 计算候选数据序列化为 JSON 后实际占用的 UTF-8 字节数。
  const size = value => new TextEncoder().encode(JSON.stringify(value)).length;
  // 记录采集失败、丢弃候选并拒绝尚未完成的用户交互。
  const fail = code => { error = code; done = true; candidate = null; if (pending) { const p = pending; pending = null; p.reject(new Error(code)); } };
  // 将适配器提供的交互文字转为字符串并限制长度。
  const text = value => String(value == null ? '' : value).slice(0, 8192);
  // 解析适配器交来的 JSON 文本，同时限制输入字符数和结果字节数。
  function parse(value) {
    if (typeof value !== 'string' || value.length > limit) throw new Error('SCHOOL_ADAPTER_INVALID_DATA');
    const parsed = JSON.parse(value);
    if (size(parsed) > limit) throw new Error('SCHOOL_CAPTURE_TOO_LARGE');
    return parsed;
  }
  // 只接收自有的白名单字段，限制字符串长度并筛选有效周次。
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
  // 限制课程记录数，并提取每门课可预览的字段。
  function courses(value) {
    if (!Array.isArray(value) || value.length > 5000) throw new Error('SCHOOL_ADAPTER_INVALID_DATA');
    return value.map(item => pick(item, courseKeys));
  }
  // 限制节次记录数，只保留编号和起止时间。
  function slots(value) {
    if (!Array.isArray(value) || value.length > 100) throw new Error('SCHOOL_ADAPTER_INVALID_DATA');
    return value.map(item => pick(item, ['number','startTime','endTime']));
  }
  // 将已净化的数据暂存在本轮候选中，超过总大小上限则终止采集。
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
  // 每次只排队一个用户交互，把本轮请求标识与等待用户回复的 Promise 关联。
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
    // 请求在操作浮窗中显示须用户确认的提示。
    showAlert: (title, content, confirmText) => ask('alert', title, content),
    // 请求用户输入文本，并将适配器提供的校验器关联到该请求。
    showPrompt: (title, tip, defaultText, validatorJsFunction) => ask('prompt', title, tip, defaultText, validatorJsFunction),
    // 校验单选项都是有界列表中的文本，再交给操作浮窗显示。
    showSingleSelection: (title, itemsJsonString, defaultSelectedIndex = 0) => {
      try {
        const items = parse(itemsJsonString);
        if (!Array.isArray(items) || items.length > 500 || items.some(item => typeof item !== 'string')) throw new Error('SCHOOL_ADAPTER_INVALID_ITEMS');
        return ask('selection', title, undefined, undefined, undefined, items.map(text), defaultSelectedIndex);
      } catch (cause) { return Promise.reject(cause); }
    },
    // 将适配器转换的课程暂存为候选，等待预览确认。
    saveImportedCourses: raw => save('courses', raw),
    // 暂存适配器给出的节次起止时间。
    savePresetTimeSlots: raw => save('timeSlots', raw),
    // 暂存适配器给出的学期和课表显示配置。
    saveCourseConfig: raw => save('config', raw),
    // 暂存适配器给出的组合课表及其可选配置。
    saveComboSchedule: raw => save('comboSchedule', raw)
  });
  // 提示接口仅作兼容，不在教务页弹出通知；完成接口通知原生端候选可以读取。
  const bridge = Object.freeze({ showToast: () => {}, notifyTaskCompletion: () => { if (alive && !done) done = true; } });
  const controller = Object.freeze({
    // 向原生端提供本轮状态；交互只交付一次，候选仅在成功结束时可读取。
    poll() {
      const result = { runId, done, error };
      if (queued) { result.interaction = queued; queued = undefined; }
      if (done && !error && alive) result.payload = candidate;
      return result;
    },
    // 只处理匹配的交互答复；校验提示可重新排队，取消则使整轮采集失败。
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
    // 使本轮宿主失效，并结束仍在等待的交互。
    cancel() { if (!alive) return; fail('SCHOOL_CAPTURE_CANCELLED'); alive = false; }
  });
  window.__campusSchoolAdapter = controller;
  window.shiguangBridgePromise = window.AndroidBridgePromise = promiseBridge;
  window.shiguangBridge = window.AndroidBridge = bridge;
  // 从适配器的词法作用域捕获具名校验函数，不从页面全局作用域取值。
  const validators = Object.create(null);
  const names = Array.from(source.matchAll(/(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(/g), m => m[1]);
  const expose = names.map(name => `validators[${JSON.stringify(name)}] = typeof ${name} === 'function' ? ${name} : undefined;`).join('\n');
  try {
    new Function('window', 'shiguangBridgePromise', 'AndroidBridgePromise', 'shiguangBridge', 'AndroidBridge', 'validators',
      source + '\n' + expose)(window, promiseBridge, promiseBridge, bridge, bridge, validators);
  } catch (_) { fail('SCHOOL_ADAPTER_FAILED'); }
  return controller;
})
