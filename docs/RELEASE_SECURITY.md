# Windows 배포 후보, 서명 및 공개 절차

**현재 상태: 공개 자동 배포 중지. 이 변경만으로 새 버전을 배포하지 않습니다.** 기존 `Release` 워크플로는 독립 검토 후에만 빌드 후보를 만드는 용도로 켤 수 있습니다. 새 코드는 태그를 푸시해도 배포하지 않으며, GitHub Actions에서 운영 서명 또는 공개하는 단계가 없습니다. 기존 배포본과 사용자 설치본은 이 변경으로 바뀌지 않습니다.

## 1. 운영 비밀 없이 후보 빌드

- 검토가 끝난 `main` 커밋에서만, 세 프로젝트 버전과 일치하는 예정 버전으로 후보를 빌드합니다. 일반 PR의 CI 설치 파일은 배포 후보로 취급하지 않습니다.
- 성공한 Actions 실행의 저장소, 커밋, 실행 ID·시도 번호, 불변 아티팩트 ID를 기록합니다. 아카이브 SHA-256과 아카이브 안 설치 파일의 SHA-256은 서로 다릅니다.
- 검토 담당자가 해당 ID에서 후보 1개를 가져와 버전·커밋·파일 해시를 독립적으로 대조합니다. 후보에 들어있는 `candidate.json`은 빌드의 자체 기록이며, 빌드가 안전하다는 독립된 증거가 아닙니다. 누락·불일치·만료 시 서명하지 않습니다.

## 2. 격리된 Windows에서 검증

- 회사 데이터와 실제 계정이 없는 승인된 환경에서 검사합니다. 설치·최초 실행·사용량 조회·종료·제거를 확인하고 예상 밖 파일 접근, 프로그램 실행, 네트워크 연결이 없는지 기록합니다.
- 운영 키 없이 별도의 테스트 키·피드로 업데이트 동작을 확인합니다. 최신 정상 버전만 받아들이고 파일 변조, 서명 검증 실패, 서명된 버전 정보 누락·불일치, 동일·이전 버전은 거부해야 합니다. 거부 시 기존 버전 및 사용자 설정이 보존돼야 합니다.
- 테스트 키·피드용 재빌드의 결과는 기능 증거일 뿐, 공개할 후보의 파일 동일성을 입증하지 않습니다. 기존 배포본에서 새 보안 버전으로 수동 전환, 기록 유지, 재시작도 별도로 확인합니다. 테스트만 통과했다고 회사 PC에 설치하지 않습니다.

## 3. 승인한 동일 파일만 운영 서명

- 운영 키를 가진 서명 환경은 검토 대상 저장소 스크립트, 앱, npm 설치, 빌드, 공개 권한을 실행하거나 가지지 않습니다. 사전에 검증한 서명 도구만 사용합니다. 빌드 담당자와 검토·서명 담당자를 분리할 수 없으면 자동 공개하지 않습니다.
- 승인에 사용한 커밋·버전·설치 파일 SHA-256으로 입력을 다시 확인합니다. Authenticode 서명으로 설치 파일 바이트가 달라지면 **변경된 설치 파일을 다시 검증하여 최종 해시를 확정한 뒤** 업데이트용 분리 서명을 생성합니다. Authenticode 서명과 Tauri의 업데이트 서명은 별개입니다.
- 업데이트용 분리 서명에는 앱 버전을 서명된 메타데이터로 포함해야 합니다. 서명된 버전, 설치 파일 버전, manifest가 표시하는 버전, 배포 태그가 모두 일치하는지 검증합니다. 버전 정보 없는 서명은 배포하지 않습니다.
- 운영 키가 유출됐다는 근거가 있으면 새 서명·공개를 중단하고 영향 범위 및 안전한 키 전환 경로를 먼저 승인받습니다. 기존 설치본은 보호가 자동으로 바뀌지 않습니다.

## 4. 공개는 별도 승인

- 공개 담당자가 빌드·서명 환경과 별도로 배포합니다. 다운로드 이름 호환을 위한 버전별 파일과 별칭이 동일한 설치 파일인지, 해시·서명·manifest·태그가 승인 기록과 일치하는지 확인합니다. 공개된 버전을 덮어쓰지 않습니다.
- 새 버전 승인 전까지 기존 다운로드와 서비스는 유지합니다. 운영 전환·Windows 검증·서명 도구·승인 설정이 확인되기 전에는 공개 자동화나 운영 키 접근을 다시 열지 않습니다.

## 5. Windows 업데이트 파일 형식과 의존성

- Windows 업데이트는 서명된 NSIS 실행 파일(.exe)만 사용합니다. 사용하지 않는 ZIP 압축 해제 기능을 제외했습니다. 격리된 Windows에서 테스트 키로 서명한 .exe 업데이트의 정상 처리와 ZIP 거부를 확인하기 전에는 배포하지 않습니다.
- Windows 의존성에서 rustls 0.23.46과 cookie 0.18.3을 확인했습니다. Cargo.lock의 glib 경고는 Windows 대상 의존성에는 해당하지 않지만, 다른 운영체제의 빌드 안전성을 뜻하지 않습니다.

## Release approval record

Before production signing, have an independent reviewer record the exact reviewed
workflow ref and commit, successful run ID and attempt, immutable artifact ID,
archive SHA-256, unsigned installer SHA-256, and approved version outside the
candidate bundle. The signing environment must obtain these approved values
independently, redownload the named artifact and stop on value mismatch. Do not
run the installer, candidate scripts, npm, or a candidate-provided verifier in
the key-bearing environment. If Authenticode changes the file, record the final
installer SHA-256 and apply the updater signature only after that change. The
publisher must not hold the updater key; verify final installer bytes, signed
version and manifest before making a staged release visible. Keep publication
paused if independent approval or verification is unavailable.

For offline checking (outside the signing environment), the verifier requires a
trusted updater public-key config, the final installer, its detached signature,
and the independently approved version. Example:
`npm run verify:updater-signature -- trusted-config.json installer.exe installer.exe.sig 1.2.18`.
A valid signature alone is not sufficient: missing, duplicate, invalid, or
mismatched signed version metadata fails the verifier.
