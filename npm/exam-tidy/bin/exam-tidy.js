#!/usr/bin/env node
'use strict';

// 동봉한 Windows 실행 파일을 그대로 실행하고 종료 코드를 넘겨준다.
const { spawnSync } = require('node:child_process');
const path = require('node:path');
const fs = require('node:fs');

const key = `${process.platform}-${process.arch}`;
const exe = path.join(__dirname, '..', 'vendor', key, process.platform === 'win32' ? 'exam-tidy.exe' : 'exam-tidy');

if (!fs.existsSync(exe)) {
  console.error(`exam-tidy: 이 환경(${key})용 실행 파일이 없습니다. 현재는 Windows x64만 지원합니다.`);
  process.exit(1);
}

const r = spawnSync(exe, process.argv.slice(2), { stdio: 'inherit', windowsHide: false });
if (r.error) {
  console.error(`exam-tidy: 실행 실패: ${r.error.message}`);
  process.exit(1);
}
process.exit(r.status ?? 1);
