# RestfulBox for OpenIDEA

在 [OpenIDEA](https://github.com/l0ng-ai/openidea) 中还原 IntelliJ IDEA **RestfulBox** 最高频的两个核心功能：

1. **右侧 RestfulBox 工具窗口（接口树 + 内置 HTTP 调试客户端）**
   - 在 Controller 接口方法左侧行槽显示跳转图标，点击直接定位到右侧接口树并自动填充请求参数
   - 自动识别 Maven（`pom.xml`）与 Gradle（`settings.gradle` / `.kts`）模块
   - 支持 **Spring MVC**（`@RestController` / `@Controller` / `@RequestMapping` / `@GetMapping` 等）、**OpenFeign**（`@FeignClient`）和 **JAX-RS**（`@Path` / `@GET` 等）的 Java/Kotlin 接口扫描
   - 按 `@Tag(name)` / `@Api(tags)` / Javadoc 类注释自动分组，支持在「模块 › 控制器注释」「按控制器注释」「仅按模块」三种分组模式间切换
   - 内置 HTTP 客户端：自动解析 `application*.yml` / `application*.properties` 的 `server.port` 与 `context-path`，支持多环境管理、`Headers` / `Params`（与 URL 自动联动）、`@RequestBody` DTO 自动生成 JSON 示例、`Response` 格式化与请求历史持久化

2. **随处搜索（Search Everywhere）`接口` Tab**
   - 连按两次 `Shift` 后切到 **`接口`** 标签页
   - 支持按 URL 路径、接口注释（`@Operation` / `@ApiOperation` / Javadoc）、Controller 注释、类名、方法名或模块名模糊检索
   - 展示请求类型标识、接口中文注释、完整路径及所属模块与控制器方法，回车直达源码声明行

---

## 安装方式

### 方式一：直接安装 `.oiplugin` 安装包
1. 从本仓库 [Releases](https://github.com/yunmx/openidea-restfulbox/releases) 或 `dist/` 获取 `yunmx.restfulbox-0.1.3.oiplugin`
2. 在 OpenIDEA 中打开 **设置（Settings）→ 插件（Plugins）→ 从磁盘安装插件包…**，选择该文件并确认权限

### 方式二：从源码构建并链接
前置依赖：Rust（`wasm32-wasip2` target）与 `openidea-plugin` CLI：

```sh
rustup target add wasm32-wasip2
cargo install --locked --git https://github.com/l0ng-ai/openidea ide-host --bin openidea-plugin
```

构建、校验与本地链接：

```sh
cargo test
cargo build --release --target wasm32-wasip2
mkdir -p dist && cp target/wasm32-wasip2/release/openidea_restfulbox.wasm dist/plugin.wasm
openidea-plugin check .
openidea-plugin pack . --out dist/yunmx.restfulbox-0.1.3.oiplugin
openidea-plugin link .
```

然后在 OpenIDEA **设置 → 插件** 中启用并重新加载 `RestfulBox`。

---

## 权限说明

- `project.read` / `editor.read`：扫描项目源码、读取当前编辑器光标位置用于跳转与复制 URL
- `storage` / `events`：缓存扫描结果、保存多环境配置与历史记录，并在文件保存/变更时自动刷新
- `clipboard`：复制接口 URL 与响应内容
- `net:localhost` / `net:127.0.0.1` / `net:ask`：请求本机及任意 `https://` 接口（首次请求外部域名时弹窗确认）
- `net:setting:customHost` / `net.http:setting:customHost`：如需请求非本机的明文 `http://` 测试地址，可在 **设置 → 插件 → RestfulBox → 自定义服务域名/地址** 中填写并确认授权
