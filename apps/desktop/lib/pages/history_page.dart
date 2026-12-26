import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';
import '../widgets/common.dart';

Future<void> _confirmClearHistory(BuildContext context, AppState state) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('清空会话历史'),
      content: const Text('将删除本机保存的全部会话摘要，且不可恢复。'),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('取消'),
        ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: const Text('清空'),
        ),
      ],
    ),
  );
  if (confirmed == true) state.clearHistory();
}

Future<void> _confirmDeleteHistory(
  BuildContext context,
  AppState state,
  HistoryEntry entry,
) async {
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: const Text('删除会话记录'),
      content: Text('删除「${entry.name}」这条记录？'),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(context).pop(false),
          child: const Text('取消'),
        ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(true),
          child: const Text('删除'),
        ),
      ],
    ),
  );
  if (confirmed == true) state.removeHistoryEntry(entry);
}

/// 历史记录：按系统筛选本机保存的远程会话记录。
class HistoryPage extends StatelessWidget {
  const HistoryPage({super.key, required this.state});

  final AppState state;

  @override
  Widget build(BuildContext context) {
    const filters = [
      ('all', '全部'),
      ('win', 'Windows'),
      ('linux', 'Linux'),
      ('mac', 'macOS'),
    ];
    final rows = state.filteredHistory;

    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(30, 26, 30, 30),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      '历史记录',
                      style: TextStyle(
                        fontSize: 21,
                        fontWeight: FontWeight.w600,
                        color: MzColors.text,
                        letterSpacing: 0.2,
                      ),
                    ),
                    SizedBox(height: 5),
                    Text(
                      '本机保存的远程会话记录，包含连接耗时、延迟与设备来源。',
                      style: TextStyle(fontSize: 12.5, color: MzColors.muted),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 14),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final (value, label) in filters)
                    _FilterChip(
                      label: label,
                      active: state.historyFilter == value,
                      onTap: () =>
                        state.setField(() => state.historyFilter = value),
                    ),
                  if (state.history.isNotEmpty)
                    TextButton(
                      onPressed: () => _confirmClearHistory(context, state),
                      child: const Text('清空历史'),
                    ),
                ],
              ),
            ],
          ),
          const SizedBox(height: 12),
          TextField(
            onChanged: (value) =>
                state.setField(() => state.historyQuery = value),
            decoration: const InputDecoration(
              isDense: true,
              prefixIcon: Icon(Icons.search, size: 18),
              hintText: '搜索设备名称或地址',
            ),
          ),
          const SizedBox(height: 16),
          if (rows.isEmpty)
            const MzPanel(
              padding: EdgeInsets.symmetric(horizontal: 20, vertical: 28),
              child: Center(
                child: Text(
                  '暂无记录',
                  style: TextStyle(fontSize: 12, color: MzColors.dim),
                ),
              ),
            )
          else
            Column(
              children: [
                for (var i = 0; i < rows.length; i++) ...[
                  if (i > 0) const SizedBox(height: 10),
                  _HistoryRow(
                    entry: rows[i],
                    onReconnect: () => state.startConnect(rows[i].name),
                    onDelete: () => _confirmDeleteHistory(
                      context,
                      state,
                      rows[i],
                    ),
                  ),
                ],
              ],
            ),
        ],
      ),
    );
  }
}

class _FilterChip extends StatelessWidget {
  const _FilterChip({
    required this.label,
    required this.active,
    required this.onTap,
  });

  final String label;
  final bool active;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        onTap: onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 160),
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(999),
            color: active
                ? MzColors.accent.withValues(alpha: 0.14)
                : MzColors.white03,
            border: Border.all(
              color: active
                  ? MzColors.accent.withValues(alpha: 0.3)
                  : MzColors.line,
            ),
          ),
          child: Text(
            label,
            style: TextStyle(
              fontSize: 11.5,
              color: active ? const Color(0xFFFFC49B) : MzColors.muted,
            ),
          ),
        ),
      ),
    );
  }
}

class _HistoryRow extends StatelessWidget {
  const _HistoryRow({
    required this.entry,
    required this.onReconnect,
    required this.onDelete,
  });

  final HistoryEntry entry;
  final VoidCallback onReconnect;
  final VoidCallback onDelete;

  Color get _osColor => switch (entry.os) {
    'linux' => MzColors.amber,
    'mac' => const Color(0xFFC6B1FF),
    _ => const Color(0xFF8DB8FF),
  };

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(14),
        color: MzColors.white025,
        border: Border.all(color: MzColors.line),
      ),
      child: Row(
        children: [
          IconBadge(icon: Icons.monitor_outlined, color: _osColor),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  entry.name,
                  style: const TextStyle(
                    fontSize: 13,
                    fontWeight: FontWeight.w500,
                    color: MzColors.text,
                  ),
                ),
                const SizedBox(height: 3),
                Text(
                  '${entry.id} · ${entry.date}',
                  style: mzMono(size: 11, color: MzColors.dim),
                ),
              ],
            ),
          ),
          const SizedBox(width: 12),
          _Stat(label: '时长', value: entry.duration),
          const SizedBox(width: 18),
          _Stat(label: '平均延迟', value: entry.latency),
          const SizedBox(width: 18),
          _Stat(label: '状态', value: entry.status),
          const SizedBox(width: 14),
          MzButton(
            label: '重连',
            icon: Icons.sync,
            size: MzButtonSize.sm,
            onPressed: onReconnect,
          ),
          const SizedBox(width: 4),
          IconButton(
            tooltip: '删除记录',
            icon: const Icon(Icons.delete_outline, size: 18),
            onPressed: onDelete,
          ),
        ],
      ),
    );
  }
}

class _Stat extends StatelessWidget {
  const _Stat({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          value,
          style: mzMono(
            size: 12,
            weight: FontWeight.w500,
            color: MzColors.text,
          ),
        ),
        const SizedBox(height: 2),
        Text(
          label,
          style: const TextStyle(fontSize: 11, color: MzColors.muted),
        ),
      ],
    );
  }
}
