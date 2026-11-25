# (review 197) An enum's constructor that only throws: Java calls none in one, so it
# stays as it is.
.class public final enum Lt/smali/ThrEn;
.super Ljava/lang/Enum;
.annotation system Ldalvik/annotation/Signature;
    value = { "Ljava/lang/Enum<Lt/smali/ThrEn;>;" }
.end annotation
.field private static final synthetic $VALUES:[Lt/smali/ThrEn;
.method static constructor <clinit>()V
    .registers 1
    const/4 v0, 0
    new-array v0, v0, [Lt/smali/ThrEn;
    sput-object v0, Lt/smali/ThrEn;->$VALUES:[Lt/smali/ThrEn;
    return-void
.end method
.method private constructor <init>(Ljava/lang/String;I)V
    .registers 4
    const/4 v0, 0
    throw v0
.end method
