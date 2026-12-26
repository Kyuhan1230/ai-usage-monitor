# Windows 업데이트 검증

공개 저장소에 시험용 릴리스를 만들던 절차는 1.2.18에서 종료했습니다. 기존에 배포한 버전과 최신 다운로드를 시험용으로 바꾸지 마세요.

1. Windows에서 `npm ci --ignore-scripts` 후 `npm test`, `npm run test:signatures`, `npm run audit:windows`를 실행합니다.
2. 일회용 테스트 키로 정상 서명, 1바이트 변조, 다른 버전과의 조합, 버전 필드가 없는 서명의 검증 결과를 확인합니다. 설치 직전 버전 변경과 다른 파일 주소는 Rust 테스트에서 검사합니다.
3. 배포할 때는 보호된 main의 검증된 커밋에만 버전 태그를 만듭니다. GitHub Actions의 네 작업이 모두 성공했는지 확인합니다.
4. 공개된 설치 파일, 별칭, 서명, 최신 manifest를 다시 내려받아 두 설치 파일의 SHA-256을 비교합니다. `npm run verify:updater-manifest -- <manifest> <installer> <signature> <tag>` 및 `npm run verify:updater-signature -- src-tauri/tauri.conf.json <installer> <signature> <version>`을 실행합니다. 버전에는 v를 붙이지 않습니다.
5. 실제 설치와 이전 버전에서의 업그레이드는 별도 Windows 테스트 환경에서 실행하고 설정 및 기록 보존, 재시작, 제거를 확인합니다. 파일 검증만으로 설치 동작까지 확인할 수는 없습니다.
