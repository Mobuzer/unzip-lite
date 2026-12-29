| 用例 | 结果 | 详情 |
|---|---|---|
| 列表：zip_plain | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：zip_gbk | 通过 | 2 个条目，首个：中文文件.txt（20 字节） |
| 列表：zip_zipcrypto | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：zip_aes256 | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：sevenz_plain | 通过 | 6 个条目，首个：empty（0 字节） |
| 列表：sevenz_aes | 通过 | 6 个条目，首个：empty（0 字节） |
| 列表：sevenz_aes_hdr（带密码） | 通过 | 6 个条目，首个：empty（0 字节） |
| 列表：tar_plain | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：tar_gz | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：tar_bz2 | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：tar_xz | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：tar_zst | 通过 | 6 个条目，首个：empty/（0 字节） |
| 列表：single_gz | 通过 | 1 个条目，首个：single_hello.txt（0 字节） |
| 列表：single_bz2 | 通过 | 1 个条目，首个：single_hello.txt（0 字节） |
| 列表：single_xz | 通过 | 1 个条目，首个：single_hello.txt（0 字节） |
| 列表：single_zst | 通过 | 1 个条目，首个：single_hello.txt（0 字节） |
| 列表：rar4_normal | 通过 | 6 个条目，首个：LibarchiveAddingTest.html（20111 字节） |
| 列表：rar4_unicode | 通过 | 6 个条目，首个：表だよ/新しいフォルダ/新規テキスト ドキュメント.txt（0 字节） |
| 列表：rar5_stored | 通过 | 1 个条目，首个：helloworld.txt（29 字节） |
| 列表：rar5_compressed | 通过 | 1 个条目，首个：test.bin（1200 字节） |
| 列表：rar5_multiple_files | 通过 | 4 个条目，首个：test1.bin（4096 字节） |
| 解压：zip_plain | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：zip_zipcrypto（密码 123456） | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：zip_aes256（密码 123456） | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：sevenz_plain | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：sevenz_aes（密码 123456） | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：sevenz_aes_hdr（密码 123456） | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：tar_plain | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：tar_gz | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：tar_bz2 | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：tar_xz | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：tar_zst | 通过 | 写入 3 个文件，跳过 0 个，共 200068 字节，内容校验通过 |
| 解压：single_gz | 通过 | 单文件解压一致（34 字节） |
| 解压：single_bz2 | 通过 | 单文件解压一致（34 字节） |
| 解压：single_xz | 通过 | 单文件解压一致（34 字节） |
| 解压：single_zst | 通过 | 单文件解压一致（34 字节） |
| 解压：zip_gbk 中文文件名 | 通过 | 中文名解码正确：中文文件.txt←文件名按 GBK 解码；目录/子文件.txt←文件名按 GBK 解码 |
| 错误：zip_zipcrypto 无密码 | 通过 | 按预期拒绝：[PasswordRequired] 需要输入密码 |
| 错误：zip_zipcrypto 密码错误 | 通过 | 按预期拒绝：[WrongPassword] 密码错误 |
| 错误：zip_aes256 无密码 | 通过 | 按预期拒绝：[PasswordRequired] 需要输入密码 |
| 错误：zip_aes256 密码错误 | 通过 | 按预期拒绝：[WrongPassword] 密码错误 |
| 错误：sevenz_aes 无密码 | 通过 | 按预期拒绝：[PasswordRequired] 需要输入密码 |
| 错误：sevenz_aes 密码错误 | 通过 | 按预期拒绝：[WrongPassword] 密码错误 |
| 错误：sevenz_aes_hdr 无密码列表 | 通过 | 按预期拒绝：[PasswordRequired] 需要输入密码 |
| 错误：sevenz_aes_hdr 无密码解压 | 通过 | 按预期拒绝：[PasswordRequired] 需要输入密码 |
| 错误：sevenz_aes_hdr 密码错误 | 通过 | 按预期拒绝：[WrongPassword] 密码错误 |
| 解压：rar4_normal | 通过 | 写入 3 个文件，跳过 1 个，共 40242 字节，内容校验通过 |
| 解压：rar4_unicode | 通过 | 写入 3 个文件，跳过 1 个，共 21 字节，内容校验通过 |
| 解压：rar5_stored | 通过 | 写入 1 个文件，跳过 0 个，共 29 字节，内容校验通过 |
| 解压：rar5_compressed | 通过 | 写入 1 个文件，跳过 0 个，共 1200 字节，内容校验通过 |
| 解压：rar5_multiple_files | 通过 | 写入 4 个文件，跳过 0 个，共 16384 字节，内容校验通过 |
| 错误：rar4_encrypted（普通样本） | 通过 | 按预期拒绝：[RarEncrypted] 该 RAR 压缩包已加密，内置开源引擎不支持解密 RAR（需要可选的 UnRAR 模块） |
| 错误：rar5_encrypted（普通样本） | 通过 | 按预期拒绝：[RarEncrypted] 该 RAR 压缩包已加密，内置开源引擎不支持解密 RAR（需要可选的 UnRAR 模块） |
| 错误：rar5_encrypted_names 列表 | 通过 | 按预期拒绝：[RarEncrypted] 该 RAR 压缩包已加密，内置开源引擎不支持解密 RAR（需要可选的 UnRAR 模块） |
| 安全：zip 路径穿越必须拦截 | 通过 | 已拦截越界路径 ../evil.txt，未写出任何越界文件 |
| 健壮性：corrupt.zip 不崩溃 | 通过 | 已报错且未崩溃：[Corrupt] 压缩包已损坏或格式不正确：invalid Zip archive: Could not find EOCD |
| 健壮性：取消解压 | 通过 | 第一次进度回调即取消成功（回调 1 次） |
| 覆盖策略：Ask 遇同名返回 Conflict | 通过 | 按预期冲突：hello.txt |
| 覆盖策略：Rename 生成新文件名 | 通过 | 同名文件改名为 hello (1).txt |
