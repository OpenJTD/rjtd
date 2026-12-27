# 開発作業

実行順は [roadmap](docs/ROADMAP.ja.md)、現在の能力と M1–M6 は [機能状況](docs/FEATURE-STATUS.ja.md)、
計測は [検証](docs/VALIDATION.ja.md) を参照する。[以前の全 backlog](rjtd/docs/research/legacy-backlog.ja.md) に
完了実験・未解決調査・反例を保持した。元の open 項目は固有の根拠で完了するまで未解決である。

## 解釈コア

- [x] 混在した source 認識、描画、app state を分類する。
- [x] 認識結果を model に置き、flow/span/raw/unknown/資源上限を保持する。
- [x] font/renderer 初期化なしの解析・model 調査を検証する。

実装整理は model/source、optional rendering、app 内部 module の境界であり独立 renderer crate は作成していない。
source-only consumerと生成SDK契約を検証し、公開互換methodはconsumer review後も保持する。
未確定の形式/編集研究は未完了として残す。

## 再現可能な解釈検証

- [x] 既存 test/診断を使う許可済み合成最小 fixture を選ぶ。
- [x] 選択セットの作成経路/version、識別、command、revision、期待観測、反例を記録する。
- [x] 別 source copy で再現し private/欠落/skip/未対応を分けて報告する。
- [x] 最新版 private native text 最小セットを別に検証する。二つの作成本文/四ファイル、独立 hash 完全比較、source-only model 解析が通過した。
- [ ] [portable 最小セット](rjtd-testdata/INTERPRETATION.ja.md) を許可済み native/独立 version の根拠へ広げる。合成セットの local 再現は形式の独立確認ではない。

## 描画と app 境界

- [x] 保存原本行/page 指示と fallback 計算を分ける。
- [x] font 計測、出力単位、SVG/page layer、paint を model の外側へ移す。
- [x] HwpDocument 名、generated binding、viewer caller、未使用互換 method を一緒に確認する。
- [x] 移動中の source/model、出力回帰、WASM/browser contract を保持する。

## 根拠と coverage

- [x] 中央揃え・右揃えのルビの親文字（selector `0x0009`・`0x0011`）を、注記が後ろに続くとき本文として読む。根拠と残る未確認は[研究記録 0003](rjtd/docs/research/0003-document-text.ja.md) を参照。
- [ ] 脚注 print/placement/separator field を識別できる根拠で解読する。
- [ ] 日本語 tracking/distribution、bookmark normalization、inline baseline を解決する。
- [ ] 独立文書/version へ広げ、過去 pagination/orientation 反例を保持する。
- [x] 本文の読み取りで、受け入れた `0x001c 0x0010` の row header record を飛ばす。record の中の `0x001d` が後ろの本文を落とすことと、`0x001f` が余分な字を出すことがなくなる。根拠と残る未確認は[研究記録 0003](rjtd/docs/research/0003-document-text.ja.md) を参照。
- [x] `QLSTV.01` の索引が複数の保存ブロックにわたる、または最後の語が 1 より大きい、長い `/DocumentText` の本文を読む。[研究記録 0003](rjtd/docs/research/0003-document-text.ja.md) を参照。
- [x] 検証済みの QLST で、分割されたインライン値とサロゲートペア、非連続ブロックにある本文を復元し、各物理範囲を読み順に保持する（#31〜33）。
- [x] 索引付きの横書き本文で、整合する改行・改ページ情報を使い（#34）、行やページをまたぐルビの読みを欠落なく表示する（#35）。
- [ ] 利用許可のある原本が入手できたら、`lb1-n60000` とルビの 2 件を一太郎の PDF と照合する。[検証記録](docs/VALIDATION.ja.md) を参照。
- [x] 追加 dependency なしの制限付き stdin/file malformed-input target と決定的 mutation smoke 検証を追加する。
- [ ] coverage-guided fuzzing、seed 多様性、必要な resource-boundary 回帰を拡張する。smoke 成功を網羅的 robustness としない。

## 編集と release 準備

- [x] 未知 stream と directory 関係を含む原本 CFB 全バイトを保持し、選択的な解釈用 stream とは別に directory ID と上限付きの stream 回復を提供する。
- [x] 実験的な同長 ASCII 原本 patch を追加し、期待バイト一致、物理 allocation、local 再解析と未知バイト保持を検証する。
- [ ] 構造保持 edit/save/reopen と unknown 保持を操作ごとに検証する。
- [ ] rich clipboard/selection/hit test を確立した JTD 意味と対応付ける。
- [x] 次 version の前に 0.0.1/未割当名前提の release tool を更新する。

新しい結果の統合では [文書の管理区分](README.ja.md#ドキュメント) に従い、現行 task、能力範囲、
日付付き根拠、過去記録を各管理文書で更新する。共同規定/schema review と他 repository への移入は今回の local 作業外とする。
