//! 한글 자동화 보안 승인 모듈.
//!
//! 한글은 자동화(`HWPFrame.HwpObject`)로 파일을 열거나 저장할 때, `RegisterModule("FilePathCheckDLL", <이름>)`으로
//! 등록된 DLL의 `IsAccessiblePath`에 그 경로를 써도 되는지 묻는다. 등록된 모듈이 없으면 매번 보안 알림 창을 띄운다.
//! 이 모듈은 한컴이 배포하는 예제 모듈(FilePathCheckerModuleExample)과 같이 늘 허용(1)을 돌려준다.
//!
//! 한글은 32비트(x86) 또는 64비트(x64)이므로 두 가지로 빌드해 `assets/hancom-security/`에 둔다
//! (`scripts/build-hancom-security.ps1`). 등록은 `hwpx-common`이 처음 한글을 쓸 때 알아서 한다.

use core::ffi::c_void;

/// 한글이 묻는 경로 접근 허용 여부. 인자 4개(stdcall, 16바이트)는 쓰지 않는다.
#[unsafe(no_mangle)]
pub extern "system" fn IsAccessiblePath(
    _a: *const c_void,
    _b: *const c_void,
    _c: *const c_void,
    _d: *const c_void,
) -> i32 {
    1
}
