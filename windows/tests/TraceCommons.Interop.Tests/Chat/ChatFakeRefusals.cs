namespace TraceCommons.Interop.Tests;

/// <summary>
/// How the test fakes of other screens answer a Gateway Chat call: refused
/// by name, as a daemon without Chat refuses it (checklist item 7). Each
/// name is listed literally; <c>ChatListTests</c> checks this list against
/// <see cref="TraceCommons.Interop.Chat.ChatMethods.All"/>.
/// </summary>
internal static class ChatFakeRefusals
{
    public const string Label = "unknown_method";

    public const string Frame = """{"id":1,"error":{"code":"unknown_method","message":"unknown_method"}}""";

    public static bool Refuses(string method) => method switch
    {
        "chat_list_models" => true,
        "chat_list_threads" => true,
        "chat_get_thread" => true,
        "chat_create_thread" => true,
        "chat_update_thread" => true,
        "chat_send_message" => true,
        "chat_cancel_stream" => true,
        "chat_delete_thread" => true,
        "chat_get_receipt" => true,
        "chat_select_version" => true,
        "chat_list_tools" => true,
        "chat_set_tool_enabled" => true,
        "chat_resolve_tool_call" => true,
        "chat_set_tool_credential" => true,
        _ => false,
    };
}
