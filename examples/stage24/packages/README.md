# 发布并导入 Velo 包

在本目录执行以下命令。注册表完全在本地，消费项目声明了 `plus-one = "^1.2"`。

```sh
velo pkg pack plus-one
velo pkg publish plus-one --registry target/registry
velo pkg consumer
velo run consumer
velo pkg consumer --offline
```

程序输出 `42`。第二次运行可从第三条命令开始。相同版本不能重复发布。包名的连字符在模块名中变成下划线。版本选择、缓存和 HTTP 注册表协议见[包管理指南](../../../docs/PACKAGES.md)。
