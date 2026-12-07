// 可见课表提取脚本：遍历页面表格及单元格，将可读文本整理为受限大小的捕获结果。
// 以立即执行表达式返回结果供原生端读取，行列和字节上限限制网页提供的数据规模。
(() => {
  const maxBytes = 512 * 1024;
  const maxRows = 200;
  const maxColumns = 100;
  // Schema references: lingion/sleepy, app/src/main/java/com/lingion/sleepy/data/jw/
  // JwNewUrpParser.kt, JwNewZfParser.kt, JwKingosoftParser.kt,
  // JwQzParser.kt and JwQzAppParser.kt (raw.githubusercontent.com/lingion/sleepy/main/).
  // Only JSON literals and own data properties are read. No page code, getters,
  // network requests, storage or session credentials participate in capture.
  const own = (value, key) => value && typeof value === 'object'
    ? Object.getOwnPropertyDescriptor(value, key)?.value : undefined;
  const scalar = value => typeof value === 'string' || typeof value === 'number';
  const pick = (value, keys) => Object.fromEntries(keys.flatMap(key => {
    const item = own(value, key);
    return scalar(item) ? [[key, item]] : [];
  }));
  let items = 0;
  const bounded = list => {
    if (!Array.isArray(list)) return [];
    items += list.length;
    if (list.length > 1000 || items > 5000) throw new Error('SCHOOL_CAPTURE_TOO_LARGE');
    return list;
  };
  const zfKeys = ['kcm', 'kcmc', 'xm', 'jsxm', 'xqj', 'xqjmc', 'jcs', 'jc', 'zcd', 'cdmc'];
  const arrangementKeys = ['coureName', 'classDay', 'classSessions', 'continuingSession', 'classWeek', 'campusName', 'teachingBuildingName', 'classroomName'];
  function recognize(value) {
    const weeks = own(value, 'weeks');
    if (Array.isArray(weeks) && weeks.some(week => Array.isArray(own(week, 'data')) &&
      own(week, 'data').some(grid => Array.isArray(own(grid, 'courses')) &&
        own(grid, 'courses').some(row => own(row, 'courseName') && own(row, 'classTime') &&
          (own(row, 'classWeek') || own(row, 'classWeekDetails')))))) {
      return { protocol: 'qiangzhi', protocolData: { weeks: bounded(weeks).map(week => ({
        data: bounded(own(week, 'data')).map(grid => ({
          courses: bounded(own(grid, 'courses')).map(row => pick(row,
            ['courseName', 'teacherName', 'classroomNub', 'classroomName', 'location', 'classTime', 'classWeek', 'classWeekDetails'])),
        })),
      })) } };
    }
    const dates = own(value, 'dateList');
    if (Array.isArray(dates) && dates.some(date => Array.isArray(own(date, 'selectCourseList')) &&
      own(date, 'selectCourseList').some(course => Array.isArray(own(course, 'timeAndPlaceList'))))) {
      return { protocol: 'urp', protocolData: { dateList: bounded(dates).map(date => ({
        selectCourseList: bounded(own(date, 'selectCourseList')).map(course => ({
          ...pick(course, ['courseName', 'attendClassTeacher']),
          timeAndPlaceList: bounded(own(course, 'timeAndPlaceList')).map(row => pick(row, arrangementKeys)),
        })),
      })) } };
    }
    const rows = own(value, 'kbList');
    if (Array.isArray(rows) && rows.some(row => (own(row, 'kcm') || own(row, 'kcmc')) &&
      own(row, 'xqj') !== undefined && (own(row, 'jcs') || own(row, 'jc')) && own(row, 'zcd') !== undefined &&
      !['teaxms', 'jxcdmcs', 'jcdm2', 'zcs'].some(key => own(row, key) !== undefined))) {
      return { protocol: 'zhengfang', protocolData: { kbList: bounded(rows).map(row => pick(row, zfKeys)) } };
    }
    if (Array.isArray(value) && value.some(bucket => Array.from({ length: 7 }, (_, i) => own(bucket, `week${i + 1}`))
      .some(rows => Array.isArray(rows) && rows.some(row => own(row, 'kcmc') && own(row, 'jcxx'))))) {
      return { protocol: 'kingosoft', protocolData: bounded(value).map(bucket => {
        if (bucket === null || bucket === '') return bucket;
        return Object.fromEntries(Array.from({ length: 7 }, (_, i) => {
          const key = `week${i + 1}`;
          return [key, bounded(own(bucket, key)).map(row => pick(row, ['kcmc', 'jcxx', 'skdd', 'rkjs']))];
        }));
      }) };
    }
    return undefined;
  }
  let visited = 0;
  function find(value, depth = 0) {
    if (!value || typeof value !== 'object' || depth > 5) return undefined;
    if (++visited > 5000) throw new Error('SCHOOL_CAPTURE_TOO_LARGE');
    const found = recognize(value);
    if (found) return found;
    // Bounded wrapper traversal without invoking arbitrary object accessors.
    const keys = Array.isArray(value) ? Object.keys(value).slice(0, 1000) : ['data', 'result', 'datas', 'kbxx', 'xskbcx_json'];
    for (const key of keys) {
      const nested = find(own(value, key), depth + 1);
      if (nested) return nested;
    }
  }
  function jsonLiterals(text) {
    const values = [];
    if (text.length > 512 * 1024) return values;
    // Balanced JSON containers only; assignments are never executed.
    let start = -1, depth = 0, quoted = false, escaped = false;
    for (let i = 0; i < text.length && values.length < 50; i++) {
      const c = text[i];
      if (quoted) {
        if (escaped) escaped = false;
        else if (c === '\\') escaped = true;
        else if (c === '"') quoted = false;
        continue;
      }
      if (c === '"') { quoted = true; continue; }
      if (c === '{' || c === '[') { if (depth++ === 0) start = i; }
      else if ((c === '}' || c === ']') && depth > 0 && --depth === 0) {
        try { values.push(JSON.parse(text.slice(start, i + 1))); } catch { /* Not JSON. */ }
      }
    }
    return values;
  }
  const documents = [document];
  const windows = [typeof window === 'undefined' ? undefined : window];
  for (let i = 0; i < documents.length && documents.length < 10; i++) {
    for (const frame of Array.from(documents[i].querySelectorAll('iframe,frame')).slice(0, 10 - documents.length)) {
      try {
        const child = frame.contentDocument;
        if (child && !documents.includes(child)) { documents.push(child); windows.push(frame.contentWindow); }
      } catch { /* Cross-origin frames remain isolated. */ }
    }
  }
  if (documents.some(doc => doc.readyState !== 'complete')) return { error: 'SCHOOL_PAGE_LOADING' };
  // Login controls, not arbitrary words in a course title or navigation menu.
  if (documents.some(doc => Array.from(doc.querySelectorAll('input[type="password"]')).some(input => input.getClientRects().length > 0))) {
    return { error: 'SCHOOL_LOGIN_PAGE' };
  }
  let family;
  try {
    for (let i = 0; i < documents.length && !family; i++) {
      for (const key of ['kbxx_json', 'xskbcx_json', 'kbxx', 'kbList', 'dateList', 'weeks']) {
        let data = own(windows[i], key);
        if (typeof data === 'string') {
          if (data.length > 512 * 1024) throw new Error('SCHOOL_CAPTURE_TOO_LARGE');
          try { data = JSON.parse(data); } catch { continue; }
        }
        family = find(['kbList', 'dateList', 'weeks'].includes(key) ? { [key]: data } : data);
        if (family) break;
      }
      if (family) break;
      for (const node of Array.from(documents[i].querySelectorAll('script:not([src])')).slice(0, 100)) {
        for (const data of jsonLiterals(node.textContent ?? '')) {
          family = find(data);
          if (family) break;
        }
        if (family) break;
      }
    }
  } catch { return { error: 'SCHOOL_CAPTURE_TOO_LARGE' }; }
  // Classic Qiangzhi semantic DOM wrapper, restricted to explicit coordinates.
  if (!family) {
    const courses = [];
    for (const doc of documents) {
      for (const table of Array.from(doc.querySelectorAll('table#kbtable, table#timetable'))) {
        if (!table.getClientRects().length) continue;
        const day = text => {
          const match = /^(?:星期|周)([一二三四五六日天])$/.exec(text.trim());
          return match ? Math.min(7, '一二三四五六日天'.indexOf(match[1]) + 1) : 0;
        };
        const header = Array.from(table.rows).find(row => Array.from(row.cells).filter(cell => day(cell.textContent ?? '')).length === 7);
        if (!header) continue;
        const days = Array.from(header.cells).map(cell => day(cell.textContent ?? ''));
        for (const content of Array.from(table.querySelectorAll('.kbcontent'))) {
          if (content.closest('table') !== table || !content.textContent.trim()) continue;
          const cell = content.closest('td');
          const weekday = cell ? days[cell.cellIndex] : 0;
          for (const html of content.innerHTML.split(/-{5,}/)) {
            const fragment = doc.createElement('template');
            fragment.innerHTML = html;
            const root = fragment.content;
            if (!root.textContent.trim()) continue;
            const field = title => root.querySelector(`[title="${title}"]`)?.textContent?.trim() ?? '';
            const schedule = field('周次(节次)');
            const match = /^(.+?)\s*\[([^\]]+)\]\s*$/.exec(schedule);
            // Read the course-name prefix as text, never return source HTML.
            const firstField = root.querySelector('[title]');
            let name = '';
            if (firstField) {
              const range = doc.createRange();
              range.setStart(root, 0);
              range.setEndBefore(firstField);
              name = range.cloneContents().textContent.trim();
            }
            if (!weekday || !name || !match) return { error: 'SCHOOL_CAPTURE_INVALID' };
            courses.push({ kcmc: name, xqj: weekday, jc: match[2], zs: match[1],
              jsmc: field('教室') || field('上课地点'), jsxm: field('老师') || field('教师') });
            if (courses.length > 1000) return { error: 'SCHOOL_CAPTURE_TOO_LARGE' };
          }
        }
      }
    }
    if (courses.length) family = { protocol: 'qiangzhi', protocolData: { courses } };
  }
  const encoder = new TextEncoder();
  let bytes = 0;
  const tables = [];
  for (const table of documents.flatMap(doc => Array.from(doc.querySelectorAll('table'))).slice(0, 50)) {
    if (!table.getClientRects().length) continue;
    const rows = Array.from(table.rows).slice(0, maxRows);
    const matrix = Array.from({ length: rows.length }, () => []);
    for (let r = 0; r < rows.length; r++) {
      let column = 0;
      for (const cell of Array.from(rows[r].cells).slice(0, maxColumns)) {
        while (column < maxColumns && matrix[r][column] !== undefined) column++;
        if (column >= maxColumns) break;
        const text = (cell.innerText ?? cell.textContent ?? '').trim();
        // HTML rowspan=0 means all remaining rows of the row group.
        const groupRows = Array.from(rows[r].parentElement.rows ?? []);
        const remainingGroupRows = groupRows.length - groupRows.indexOf(rows[r]);
        const height = Math.min(cell.rowSpan === 0 ? remainingGroupRows : Math.max(1, cell.rowSpan), rows.length - r);
        const width = Math.min(Math.max(1, cell.colSpan), maxColumns - column);
        const size = encoder.encode(text).length;
        bytes += size * width * height;
        if (bytes > maxBytes) return { error: 'SCHOOL_CAPTURE_TOO_LARGE' };
        for (let y = r; y < r + height; y++) {
          for (let x = column; x < column + width; x++) {
            if (matrix[y][x] === undefined) matrix[y][x] = text;
          }
        }
        column += width;
      }
    }
    const width = Math.max(0, ...matrix.map(row => row.length));
    const rectangular = matrix.map(row => Array.from({ length: width }, (_, column) => row[column] ?? ''));
    if (rectangular.length > 1 && rectangular.some(row => row.some(Boolean))) tables.push(rectangular);
  }
  const result = { tables, ...family };
  if (encoder.encode(JSON.stringify(result)).length > maxBytes) return { error: 'SCHOOL_CAPTURE_TOO_LARGE' };
  return result;
})()
