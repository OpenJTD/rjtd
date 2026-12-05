# rjtd-testdata

共有形式の検証に使う再配布可能な入力は [OpenJTD/corpus](https://github.com/OpenJTD/corpus)
で管理する。rjtd 固有の回帰 fixture と期待結果は、利用するテストと同じリポジトリに置く。

rjtd implementation verification のための fixture、expected output、regression test data を管理する場所である。

original sample documents と派生した expected results は分離して追跡する。

`local-samples/` は local manual checks に使う個人用ファイルを置くための場所である。
commit する対象は、再配布可能な fixtures と派生した expected results に限定する。

## Verification Tiers

[portable 解釈検証](INTERPRETATION.ja.md) は hash 付き合成最小セット、source-only test、
native/skip の明示的な報告、制限付き malformed-input target を提供する。
以下の private 入力は不要である。

以下は `rjtd/` から実行する。

```sh
# 入力がある場合のローカルテストも含めた workspace 検証。
cargo test --workspace --locked --no-fail-fast

# 名前に local_ を含むテストを除いた subset。
cargo test --workspace --locked --no-fail-fast -- --skip local_

# 統制実験の明示的な検証。ローカル source-y corpus が必要。
cargo test -p rjtd-cli --test source_y_probe --locked -- --ignored
```

合成 fixture は Rust テスト内で構築する。多くの実文書テストは未追跡の
`local-samples/` に依存し、原本や参照 PDF がない場合は早期 return する。
明示的に ignore されたテストもある。そのため `ok` は必ずしもサンプルの assertion が
実行されたことを意味しない。結果を報告するときはコマンド、利用できた入力集合、
スキップしたケースを記録する。クラウドの placeholder は実行前にダウンロードする。

source-y probe テストは `local-samples/ichitaro-source-y-probe/` の manifest、
`corpus/baseline-sweep/`、`corpus/page01-grid/` を必要とする。ローカルの来歴メモでは
native 作成文書と RTF-import surrogate を区別している。解読規則を確定するときも
この区別を維持する。
同名の旧 top-level directory は手動 guide だけであり、回帰 corpus はこの local-samples に残る。
native fixture と source-y surrogate は別入力集合である。
native CLI fixture も現在 ignored の `local-samples/native-fixtures/` にあり、test は基本 ignore である。
project 作成テキストという条件だけでは入力や参照 PDF が public checkout に含まれることにならない。67 native pair の記録は
[検証](../docs/VALIDATION.ja.md) を参照する。

[PDF 再生成スクリプト](../scripts/regenerate-pdf-output.sh) は `local-samples/` 直下の
JTD 系ファイルを読み、既定では Git 管理外の `rjtd-testdata/pdf-output/` に同名の PDF を書き出す。
artifact テストはその出力を使用する。再現精度の検証には信頼できる参照 PDF も必要である。
exporter テストは既知のページ数と向きの差を記録する。公開検証の拡充については
[ロードマップ](../docs/ROADMAP.ja.md#next-priorities) を参照する。

## 権利の境界

fixture または expected result を commit する前に、出所と再配布の許可を確認し、該当する
notice を保持する。root の Apache-2.0 は、test-input の content や、それを表現する生成
result に対する権利を単独では許諾しない。local samples は、公開を許す権利が確認できる
まで local に留める。
