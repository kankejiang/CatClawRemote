import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import 'common.dart';

/// T4.8 / L11：文件传输面板（向当前真实会话的被控端发送文件）。
Future<void> showFileTransferDialog(BuildContext context, AppState state) {
  return showDialog<void>(
    context: context,
    builder: (_) => FileTransferDialog(state: state),
  );
}

class FileTransferDialog extends StatefulWidget {
  const FileTransferDialog({super.key, required this.state});

  final AppState state;

  @override
  State<FileTransferDialog> createState() => _FileTransferDialogState();
}

class _FileTransferDialogState extends State<FileTransferDialog> {
  final TextEditingController _pathController = TextEditingController();

  @override
  void dispose() {
    _pathController.dispose();
    super.dispose();
  }

  Future<void> _send() async {
    await widget.state.sendFileToHost(_pathController.text);
  }

  Future<void> _pickFile() async {
    final picked = await widget.state.pickLocalFile();
    if (!mounted || picked == null || picked.isEmpty) return;
    _pathController.text = picked;
    _pathController.selection = TextSelection.collapsed(offset: picked.length);
  }

  Widget _entryTile(FileTransferEntry entry) {
    final total = entry.size ?? 0;
    final sent = entry.sentBytes ?? 0;
    final percent = entry.status == 'sending' && total > 0
        ? ((sent * 100) ~/ total).clamp(0, 100)
        : 0;
    final paused = entry.status == 'sending' && widget.state.fileTransferPaused;
    final statusLabel = switch (entry.status) {
      'sending' =>
        paused
            ? '已暂停'
            : percent > 0
            ? '发送中 $percent%'
            : '发送中',
      'done' => '已完成',
      'cancelled' => '已取消',
      _ => '失败',
    };
    final statusColor = switch (entry.status) {
      'sending' => MzColors.accent2,
      'done' => const Color(0xFF55E29A),
      'cancelled' => const Color(0xFFFFB86B),
      _ => const Color(0xFFFF7A85),
    };
    final icon = switch (entry.status) {
      'sending' =>
        paused ? Icons.pause_circle_outline : Icons.hourglass_bottom_outlined,
      'done' => Icons.check_circle_outline,
      'cancelled' => Icons.cancel_outlined,
      _ => Icons.error_outline,
    };
    final String detail;
    if (entry.status == 'done') {
      final size = AppState.formatFileSize(entry.size ?? 0);
      final chunks = entry.chunksSent ?? 0;
      final hash = entry.sha256 ?? '';
      final shortHash = hash.length >= 8 ? hash.substring(0, 8) : hash;
      final resumed = (entry.resumedFrom ?? 0) > 0
          ? ' · 断点续传 @ ${AppState.formatFileSize(entry.resumedFrom!)}'
          : '';
      detail = '$size · $chunks 个分块 · SHA-256 $shortHash…$resumed';
    } else if (entry.status == 'cancelled') {
      detail = '已取消（接收端保留已收分片，重新发送可断点续传）';
    } else if (entry.status == 'failed') {
      detail = entry.message ?? '未知错误';
    } else if (total > 0) {
      detail =
          '已发送 ${AppState.formatFileSize(sent)} / ${AppState.formatFileSize(total)} · ${entry.chunksSent ?? 0} 个分块${paused ? ' · 已暂停' : ''}';
    } else {
      detail = entry.path;
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(top: 2),
          child: Icon(icon, size: 16, color: statusColor),
        ),
        const SizedBox(width: 8),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      entry.name,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        fontSize: 12.5,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Text(
                    statusLabel,
                    style: TextStyle(
                      fontSize: 11.5,
                      fontWeight: FontWeight.w600,
                      color: statusColor,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 2),
              Text(
                detail,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(fontSize: 11, color: MzColors.muted),
              ),
              if (entry.status == 'sending') ...[
                const SizedBox(height: 6),
                ClipRRect(
                  borderRadius: BorderRadius.circular(2),
                  child: LinearProgressIndicator(
                    value: total > 0 ? sent / total : null,
                    minHeight: 4,
                    backgroundColor: MzColors.line,
                    color: MzColors.accent2,
                  ),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    return Dialog(
      backgroundColor: Colors.transparent,
      insetPadding: const EdgeInsets.all(20),
      child: Container(
        width: 620,
        padding: const EdgeInsets.all(24),
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(20),
          gradient: const LinearGradient(
            begin: Alignment.topLeft,
            end: Alignment.bottomRight,
            colors: [Color(0xFF141D2C), Color(0xFF0C121C)],
          ),
          border: Border.all(color: Colors.white.withValues(alpha: 0.13)),
          boxShadow: [
            BoxShadow(
              color: Colors.black.withValues(alpha: 0.65),
              blurRadius: 90,
              offset: const Offset(0, 36),
            ),
          ],
        ),
        child: ListenableBuilder(
          listenable: widget.state,
          builder: (context, _) {
            final entries = widget.state.fileTransfers;
            return Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    const IconBadge(
                      icon: Icons.folder_shared_outlined,
                      color: MzColors.accent,
                      size: 42,
                      radius: 12,
                      iconSize: 20,
                    ),
                    const SizedBox(width: 12),
                    const Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            '文件传输',
                            style: TextStyle(
                              fontSize: 17,
                              fontWeight: FontWeight.w600,
                              color: MzColors.text,
                            ),
                          ),
                          SizedBox(height: 3),
                          Text(
                            '经加密 DataChannel 发送到被控端（64KB 分块 + SHA-256 校验 + 断点续传，可暂停/取消）',
                            style: TextStyle(
                              fontSize: 12,
                              color: MzColors.muted,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
                if (widget.state.pendingFileCount > 0) ...[
                  const SizedBox(height: 8),
                  Text(
                    '队列中还有 ${widget.state.pendingFileCount} 个文件',
                    style: const TextStyle(fontSize: 11, color: MzColors.dim),
                  ),
                ],
                const SizedBox(height: 16),
                const Text(
                  '本地文件路径',
                  style: TextStyle(fontSize: 12, color: MzColors.muted),
                ),
                const SizedBox(height: 6),
                Row(
                  children: [
                    Expanded(
                      child: MzTextField(
                        controller: _pathController,
                        hint: '例如 /tmp/report.pdf 或 C:\\Users\\me\\report.pdf',
                        icon: Icons.insert_drive_file_outlined,
                      ),
                    ),
                    const SizedBox(width: 8),
                    MzButton(
                      label: '选择文件',
                      icon: Icons.folder_open_outlined,
                      onPressed: _pickFile,
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                MzButton(
                  label: widget.state.sendingFile ? '正在发送…' : '发送文件',
                  icon: Icons.upload_outlined,
                  variant: MzButtonVariant.primary,
                  expand: true,
                  onPressed: widget.state.sendingFile ? null : _send,
                ),
                if (widget.state.sendingFile) ...[
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      Expanded(
                        child: MzButton(
                          label: widget.state.fileTransferPaused
                              ? '继续发送'
                              : '暂停发送',
                          icon: widget.state.fileTransferPaused
                              ? Icons.play_arrow_outlined
                              : Icons.pause_outlined,
                          onPressed: widget.state.toggleFileTransferPause,
                        ),
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: MzButton(
                          label: '取消发送',
                          icon: Icons.close_outlined,
                          variant: MzButtonVariant.danger,
                          onPressed: widget.state.cancelFileTransfer,
                        ),
                      ),
                    ],
                  ),
                ],
                const SizedBox(height: 8),
                const Text(
                  '仅支持当前真实 FFI 会话；文件由被控端写入其文件接收目录（需被控端启用 --file-dir）。取消后已发送分片保留在接收端，重新发送可断点续传；接收被控端文件待后续。',
                  style: TextStyle(fontSize: 11, color: MzColors.dim),
                ),
                const SizedBox(height: 16),
                if (entries.isEmpty)
                  const Text(
                    '尚未发送文件',
                    style: TextStyle(fontSize: 12, color: MzColors.muted),
                  )
                else ...[
                  Text(
                    '本次记录（${entries.length}）',
                    style: const TextStyle(
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                      color: MzColors.text,
                    ),
                  ),
                  const SizedBox(height: 8),
                  ConstrainedBox(
                    constraints: const BoxConstraints(maxHeight: 200),
                    child: ListView.separated(
                      shrinkWrap: true,
                      itemCount: entries.length,
                      separatorBuilder: (context, index) => Padding(
                        padding: const EdgeInsets.symmetric(vertical: 8),
                        child: Divider(height: 1, color: MzColors.line),
                      ),
                      itemBuilder: (context, index) =>
                          _entryTile(entries[index]),
                    ),
                  ),
                ],
                const SizedBox(height: 18),
                MzButton(
                  label: '关闭',
                  expand: true,
                  onPressed: () => Navigator.of(context).pop(),
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}
