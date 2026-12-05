# 実験的な原本 text patch

限定した実装 profile の記録であり、一般 JTD 編集や native 対応 Save の証明ではない。
[English](source-text-patching.md)

## Local 対応操作

`Document::prepare_original_ascii_replacement` は正確な `TextSourceSpan`、期待する原本文字列、
置換文字列、出力バイト上限を受ける。

- 保持した原本 CFB に直接存在する非圧縮 `/DocumentText` が一意である。
- 原本の単一 `DocumentTextFlowKind::Text` event 内だけを対象とする。
- 空でない同長 ASCII 英数字に限り、UTF-16 と byte 座標、flow と原本バイトが一致する。
- strict CFB、完全かつ宣言 size と整合する sector chain を要求し、stream allocation 共有や
  metadata/root mini-stream 領域との重なりを拒否する。

mini/regular 論理範囲を元の物理 sector に対応付け、返した物理範囲だけを変更する。
範囲外の directory、未知 stream、padding、末尾バイトは同一である。候補を返すだけで原本 archive
や app model を変更しない。fallback 編集の保存、layout/cache 更新、stream 再配置、長さ変更、
一般 Unicode 置換、JTTC 再圧縮は行わない。

core の byte patch は container 操作だけを提供し、JTD field 意味の証明ではない。
viewer/CLI Save はこの実験 API を使用しない。

## 現在の根拠

合成回帰で mini/regular sector 境界、期待バイト不一致、無効 span と overflow、出力上限、
共有/cycle allocation、未知 stream/tail、regular text、surrogate pair 後の ASCII 範囲を検証する。
mutation の受理入力でも原本保持、directory ID 回復、対応 patch/再解析を確認する。
制限付き検証であり網羅的 fuzzing ではない。

private native JTD/JTT 三入力で各一ファイルバイトだけ異なる候補を作り、変更後 text の local
再解析と、他の全論理 stream/directory の一致を確認した。圧縮 JTTC 一入力の patch は明示的に
拒否した。native app で候補を再 open しておらず、保存 layout/cache と app 受理は未検証である。

## Native gate と追加文書

| 次の gate | 必要な観察 | Local 解析だけでは足りない理由 |
| --- | --- | --- |
| 既存候補の受理 | 既存原本と固定 patch から候補を再現し hash 確認、修復なし open、別名保存と再 open、期待 text 確認 | parser が受理しても app が拒否/修復する可能性がある |
| 同長の native 編集対照 | 同じ font/段落/設定で native `ALPHA` 原本と `BRAVO` 置換を作成し、原本と独立 text を記録 | app が変更する cache/幅/他 record を識別する |
| 長さ変更 | 周囲段落を固定した native `ALPHA` → `BRAVOX` の別対照 | allocation/count/style/source address の更新が必要になり得る |
| Unicode 拡張 | 日本語/補助文字を別々に変え、UTF-16/scalar 位置を記録 | 見かけの文字数と source unit 長は一致しない |
| Field/object | bookmark/脚注/inline object を一変数ずつ対照し native 選択/設定を記録 | address/cache/placement の意味は未解読である |

複数変更を一対照に混ぜず、reference PDF 座標合わせを原本根拠の代わりにしない。
app/version、設定、原本/候補 hash、text 導出、警告/修復、native save/reopen を記録する。
native 受理だけでは完全な layout 忠実度、他 version、lossless 再生成を証明しない。

private 候補と正確な patch recipe は tracked fixture の外に保持する。
保持や local 検証は再配布権限の確認ではない。
