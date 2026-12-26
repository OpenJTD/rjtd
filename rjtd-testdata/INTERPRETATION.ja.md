# 再現可能な解釈検証

最小セットは自作の合成バイトと既存の source-only model テストを使う。
private sample、font、renderer、別 corpus checkout、一太郎は不要である。

repository root から実行する。

```sh
python3 scripts/test_check_interpretation.py
python3 scripts/check-interpretation.py --output /tmp/rjtd-interpretation.json
python3 scripts/check-malformed-inputs.py --output /tmp/rjtd-mutations.json
```

locked dependency を cache 済みなら `--offline` を指定できる。
[manifest](../rjtd/crates/rjtd-model/tests/fixtures/interpretation/manifest.json) は
入力 hash、生成 recipe、作成種別、期待観測、反例を記録する。report は revision、dirty 状態、
Cargo version、test source hash、command、実行/欠落/skip/失敗を区別する。
選択 test の欠落・ignore、fixture 欠落・hash 不一致は portable tier の失敗となる。
未検証の主張は `unsupported` に残す。`.git` のない source snapshot には
`--root PATH --revision SOURCE_ID` を使う。別 copy の成功は、この検証の再現性を示すが
形式意味の独立確認ではない。

## 根拠の範囲

二つの `.bin` は論理 DocumentText fragment であり、native JTD ではない。
CFB test は既存 `cfb` test dependency で fragment と未解釈 `/Footnote` バイトを包む。
入力・期待 text は Apache-2.0 の自作資料であり font は含まない。
UTF-16 範囲、surrogate pair、宣言 content 外の style tail、保持対象の原本 flow/補助バイト、
style/font candidate、曖昧な入力の拒否、layout を捏造しない query を検証する。
native layout、全 version、編集、round trip の証明ではない。現 parser の保持対象は選択した
stream に限られ、未知 CFB stream 全体の保持は lossless save の前提作業として残る。

## 任意の private native text tier

入力は自動探索しない。`--native-manifest` 未指定時は `skipped` とする。
`--require-native` は全 native case の実行成功を必須とする。指定した入力の欠落、hash/text
不一致はこの flag がなくても失敗する。imported/unversioned 入力は `unsupported` となる。

local manifest は `scope: rjtd-local-native-text-v1` と `cases` を持ち、各 case に
`id`、`kind: native-authored-document`、`distribution: private-local`、正確な
`authoring_version`、`path`/`sha256`、`expected_text_path`/`expected_text_sha256` を記録する。
path は manifest directory 内の相対 path に限る。共同 OpenJTD schema は定義しない。
完全な JSON 例は [英語版](INTERPRETATION.md#optional-private-native-text-tier) を参照する。

```sh
python3 scripts/check-interpretation.py --native-manifest /path/to/local/manifest.json --require-native
```

期待結果は末尾改行を含む UTF-8 CLI stdout と完全比較し、空白や CRLF を正規化しない。
期待 text の導出方法、native 作成経路、app/version、設定、再読込、参照 PDF は private 入力と
一緒に記録する。hash だけで native 作成を証明しない。この tier は text のみを検証し、
report に private 本文は載せない。公開権限と native 作成の証拠は別に必要である。

## 制限付き malformed-input target

`fuzz_interpretation` は stdin/file を受ける `document`/`document-text` 実行 target であり、
追加 dependency を使わない。期待した parser 拒否は成功、assertion/process failure/timeout は
失敗とし、失敗した合成入力を保存する。

```sh
cd rjtd
cargo build -p rjtd-model --example fuzz_interpretation --no-default-features --locked
target/debug/examples/fuzz_interpretation document /path/to/input.jtd
target/debug/examples/fuzz_interpretation document-text /path/to/stream.bin
```

Python runner は合成 seed 五つ（mini/regular CFB と text stream 三つ）と、各 seed の
固定境界入力六つ・再現可能な mutation を使う。行ヘッダーの seed には値中のマーカー、セル、
過大な項目長を含める。生成 CFB を再生成してバイト一致を必須とし、
seed に storage timestamp を含めない。`--root`/`--revision` で物理 source snapshot を指定できる。
入力ごとに process timeout を設け、input 128 KiB、累積展開/stream 256 KiB と
record/image 上限を適用する。text map の byte/UTF-16 範囲、レコード境界と抽出 text の整合も検証する。
受理した文書では原本保持と上限付き directory ID 読み出しも確認し、対応 ASCII patch は
再解析と物理 patch 範囲以外の全バイト保持を検証する。renderer/font は初期化しない。
coverage-guided fuzzing、網羅的 robustness、native layout の
証明は今後の作業である。
